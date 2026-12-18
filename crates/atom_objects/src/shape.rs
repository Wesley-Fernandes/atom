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
    add_transitions: HashMap<PropertyKey, ShapeId>,
    delete_transitions: HashMap<PropertyKey, ShapeId>,
}

impl Shape {
    fn empty() -> Self {
        Self {
            keys: Vec::new(),
            add_transitions: HashMap::new(),
            delete_transitions: HashMap::new(),
        }
    }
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

    /// Procura o slot de uma chave na shape.
    pub fn find(&self, shape: ShapeId, key: &PropertyKey) -> Option<usize> {
        let shape = self.shapes.get(shape.0 as usize)?;
        shape.keys.iter().position(|candidate| candidate == key)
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
        if let Some(slot) = current.keys.iter().position(|candidate| candidate == key) {
            return Some((shape, slot, false));
        }
        if let Some(&next) = current.add_transitions.get(key) {
            let slot = self.shapes.get(next.0 as usize)?.keys.len() - 1;
            return Some((next, slot, true));
        }
        let mut keys = current.keys.clone();
        keys.push(key.clone());
        let slot = keys.len() - 1;
        let next = ShapeId(u32::try_from(self.shapes.len()).ok()?);
        self.shapes.push(Shape::empty());
        self.shapes[next.0 as usize].keys = keys;
        self.shapes[index].add_transitions.insert(key.clone(), next);
        Some((next, slot, true))
    }

    /// Remove uma chave criando/reutilizando uma transição de remoção.
    ///
    /// Retorna `(nova_shape, slot_removido)`, ou `None` se a chave não existe.
    pub fn delete_key(&mut self, shape: ShapeId, key: &PropertyKey) -> Option<(ShapeId, usize)> {
        let index = shape.0 as usize;
        let current = self.shapes.get(index)?;
        let removed_slot = current.keys.iter().position(|candidate| candidate == key)?;
        if let Some(&next) = current.delete_transitions.get(key) {
            return Some((next, removed_slot));
        }
        let mut keys = current.keys.clone();
        keys.remove(removed_slot);
        let next = ShapeId(u32::try_from(self.shapes.len()).ok()?);
        self.shapes.push(Shape::empty());
        self.shapes[next.0 as usize].keys = keys;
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
