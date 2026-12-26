use std::collections::HashMap;

use crate::PropertyKey;

/// Identificador de uma shape (hidden class) dentro de uma [`ShapeTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShapeId(u32);

impl ShapeId {
    /// Shape vazia inicial de toda [`ShapeTable`].
    pub const ROOT: Self = Self(0);

    /// Índice numérico da shape na tabela.
    pub fn index(self) -> u32 {
        self.0
    }
}

#[derive(Debug)]
struct Shape {
    keys: Vec<PropertyKey>,
    index: HashMap<PropertyKey, u32>,
    has_accessors: bool,
    add_transitions: HashMap<PropertyKey, ShapeId>,
    delete_transitions: HashMap<PropertyKey, ShapeId>,
}

impl Shape {
    fn empty() -> Self {
        Self {
            keys: Vec::new(),
            index: HashMap::new(),
            has_accessors: false,
            add_transitions: HashMap::new(),
            delete_transitions: HashMap::new(),
        }
    }

    fn rebuild_index(&mut self) {
        self.index.clear();
        self.index.reserve(self.keys.len());
        self.has_accessors = false;
        for (slot, key) in self.keys.iter().enumerate() {
            self.index.insert(key.clone(), slot as u32);
            self.has_accessors |= is_accessor_key(key);
        }
    }
}

fn is_accessor_key(key: &PropertyKey) -> bool {
    let units = key.as_utf16();
    units.len() >= 3
        && units[0] == 0
        && (units[1] == u16::from(b'g') || units[1] == u16::from(b's'))
        && units[2] == u16::from(b':')
}

/// Arena de shapes com transições compartilhadas por adição e remoção.
///
/// A ordem das chaves é a ordem de inserção (a enumeração ECMAScript separa
/// índices de array e chaves nomeadas no momento de listar as chaves). Objetos
/// com a mesma sequência de operações compartilham a mesma `ShapeId`.
#[derive(Debug)]
pub struct ShapeTable {
    shapes: Vec<Shape>,
}

impl ShapeTable {
    /// Cria uma tabela com apenas a shape raiz vazia.
    pub fn new() -> Self {
        Self {
            shapes: vec![Shape::empty()],
        }
    }

    /// Shape raiz (objeto sem propriedades).
    pub fn root(&self) -> ShapeId {
        ShapeId::ROOT
    }

    /// Número de shapes criadas (inclui a raiz).
    pub fn shape_count(&self) -> usize {
        self.shapes.len()
    }

    /// Retorna `true` se `shape` pertence a esta tabela.
    pub fn contains(&self, shape: ShapeId) -> bool {
        (shape.0 as usize) < self.shapes.len()
    }

    /// Chaves da shape em ordem de slot/inserção.
    pub fn keys(&self, shape: ShapeId) -> Option<&[PropertyKey]> {
        self.shapes
            .get(shape.0 as usize)
            .map(|shape| shape.keys.as_slice())
    }

    /// Indica se a shape contém alguma chave de acessor (`get`/`set`).
    pub fn has_accessors(&self, shape: ShapeId) -> bool {
        self.shapes
            .get(shape.0 as usize)
            .is_some_and(|shape| shape.has_accessors)
    }

    /// Procura o slot de uma chave na shape.
    #[inline]
    pub fn find(&self, shape: ShapeId, key: &PropertyKey) -> Option<usize> {
        let shape = self.shapes.get(shape.0 as usize)?;
        shape.index.get(key).map(|slot| *slot as usize)
    }

    /// Procura o slot de uma chave usando unidades UTF-16 emprestadas.
    ///
    /// Evita alocar uma `PropertyKey` em acessos quentes a propriedades
    /// estáticas. Para shapes pequenas a varredura linear é mais barata que
    /// hashear; shapes grandes poderiam manter um índice próprio no futuro.
    #[inline]
    pub fn find_units(&self, shape: ShapeId, units: &[u16]) -> Option<usize> {
        let shape = self.shapes.get(shape.0 as usize)?;
        shape
            .keys
            .iter()
            .position(|candidate| candidate.as_utf16() == units)
    }

    /// Procura a chave oculta de ligação `\0<prefix>:<name>` na shape.
    pub fn find_binding_slot(
        &self,
        shape: ShapeId,
        prefix: u16,
        name: &[u16],
    ) -> Option<usize> {
        let shape = self.shapes.get(shape.0 as usize)?;
        shape.keys.iter().position(|candidate| {
            let units = candidate.as_utf16();
            units.len() == name.len() + 3
                && units[0] == 0
                && units[1] == prefix
                && units[2] == u16::from(b':')
                && &units[3..] == name
        })
    }

    /// Procura a chave ou cria/reutiliza a transição de adição.
    ///
    /// Retorna `(shape_resultante, slot, adicionou)`.
    pub fn insert_key(
        &mut self,
        shape: ShapeId,
        key: &PropertyKey,
    ) -> Option<(ShapeId, usize, bool)> {
        let index = shape.0 as usize;
        let current = self.shapes.get(index)?;
        if let Some(&slot) = current.index.get(key) {
            return Some((shape, slot as usize, false));
        }
        if let Some(&next) = current.add_transitions.get(key) {
            let slot = self.shapes.get(next.0 as usize)?.keys.len() - 1;
            return Some((next, slot, true));
        }
        let mut keys = current.keys.clone();
        keys.push(key.clone());
        let slot = keys.len() - 1;
        let mut index_map = current.index.clone();
        index_map.insert(key.clone(), slot as u32);
        let has_accessors = current.has_accessors || is_accessor_key(key);
        let next = ShapeId(u32::try_from(self.shapes.len()).ok()?);
        self.shapes.push(Shape {
            keys,
            index: index_map,
            has_accessors,
            add_transitions: HashMap::new(),
            delete_transitions: HashMap::new(),
        });
        self.shapes[index].add_transitions.insert(key.clone(), next);
        Some((next, slot, true))
    }

    /// Remove uma chave criando/reutilizando uma transição de remoção.
    ///
    /// Retorna `(nova_shape, slot_removido)`, ou `None` se a chave não existe.
    pub fn delete_key(&mut self, shape: ShapeId, key: &PropertyKey) -> Option<(ShapeId, usize)> {
        let index = shape.0 as usize;
        let current = self.shapes.get(index)?;
        let removed_slot = *current.index.get(key)? as usize;
        if let Some(&next) = current.delete_transitions.get(key) {
            return Some((next, removed_slot));
        }
        let mut keys = current.keys.clone();
        keys.remove(removed_slot);
        let next = ShapeId(u32::try_from(self.shapes.len()).ok()?);
        let mut shape = Shape::empty();
        shape.keys = keys;
        shape.rebuild_index();
        self.shapes.push(shape);
        self.shapes[index]
            .delete_transitions
            .insert(key.clone(), next);
        Some((next, removed_slot))
    }
}

impl Default for ShapeTable {
    fn default() -> Self {
        Self::new()
    }
}
