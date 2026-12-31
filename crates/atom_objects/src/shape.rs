use std::cell::OnceCell;
use std::collections::HashMap;

use crate::PropertyKey;

/// Acima deste número de chaves as shapes passam a usar um índice
/// `chave -> slot` em vez de comparar chave por chave.
const INDEX_THRESHOLD: usize = 8;

/// Número máximo de nós de cadeia percorridos antes de materializar um índice
/// para a shape consultada. Como os índices são ligados a formas ancestrais
/// compartilhadas, transições novas não copiam o mapa; só a cada bloco de
/// consultas é que um novo ponto de índice é criado sob demanda.
const INDEX_DELTA: usize = 8;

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

/// Shape de objeto.
///
/// Cada shape é uma lista ligada de adições sobre uma shape base (a raiz ou
/// uma shape materializada após remoção). Guardar apenas a chave adicionada
/// evita copiar toda a lista de chaves e o índice a cada nova propriedade:
/// um objeto com N chaves ocupa O(N) no total, não O(N²).
#[derive(Debug)]
struct Shape {
    /// Shape anterior na cadeia (somente para shapes de adição).
    parent: Option<ShapeId>,
    /// Chave adicionada nesta transição (somente para shapes de adição).
    key: Option<PropertyKey>,
    /// Lista completa de chaves (somente para shapes base).
    base_keys: Vec<PropertyKey>,
    /// `true` para a raiz e shapes criadas por remoção.
    base: bool,
    /// Número total de chaves nesta shape.
    len: u32,
    has_accessors: bool,
    add_transitions: HashMap<PropertyKey, ShapeId>,
    delete_transitions: HashMap<PropertyKey, ShapeId>,
    /// Índice `chave -> slot` construído sob demanda para shapes base e para
    /// pontos de índice de cadeias grandes.
    index: OnceCell<HashMap<PropertyKey, u32>>,
}

impl Shape {
    fn base(keys: Vec<PropertyKey>, has_accessors: bool) -> Self {
        let len = u32::try_from(keys.len()).unwrap_or(u32::MAX);
        Self {
            parent: None,
            key: None,
            base_keys: keys,
            base: true,
            len,
            has_accessors,
            add_transitions: HashMap::new(),
            delete_transitions: HashMap::new(),
            index: OnceCell::new(),
        }
    }

    fn root() -> Self {
        Self::base(Vec::new(), false)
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
            shapes: vec![Shape::root()],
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
    pub fn keys(&self, shape: ShapeId) -> Option<Vec<PropertyKey>> {
        let mut chain: Vec<&PropertyKey> = Vec::new();
        let mut current = shape;
        loop {
            let shape_ref = self.shapes.get(current.0 as usize)?;
            if shape_ref.base {
                let mut out = Vec::with_capacity(shape_ref.base_keys.len() + chain.len());
                out.extend(shape_ref.base_keys.iter().cloned());
                out.extend(chain.iter().rev().map(|key| (*key).clone()));
                return Some(out);
            }
            chain.push(shape_ref.key.as_ref()?);
            current = shape_ref.parent?;
        }
    }

    /// Indica se a shape contém alguma chave de acessor (`get`/`set`).
    pub fn has_accessors(&self, shape: ShapeId) -> bool {
        self.shapes
            .get(shape.0 as usize)
            .is_some_and(|shape| shape.has_accessors)
    }

    fn base_find(&self, shape: ShapeId, key: &PropertyKey) -> Option<usize> {
        let shape_ref = self.shapes.get(shape.0 as usize)?;
        if shape_ref.base_keys.len() <= INDEX_THRESHOLD {
            return shape_ref
                .base_keys
                .iter()
                .position(|candidate| candidate == key);
        }
        if let Some(map) = shape_ref.index.get() {
            return map.get(key).map(|slot| *slot as usize);
        }
        let map: HashMap<PropertyKey, u32> = shape_ref
            .base_keys
            .iter()
            .enumerate()
            .map(|(slot, candidate)| (candidate.clone(), slot as u32))
            .collect();
        let found = map.get(key).map(|slot| *slot as usize);
        let _ = shape_ref.index.set(map);
        found
    }

    fn base_find_units(&self, shape: ShapeId, units: &[u16]) -> Option<usize> {
        let shape_ref = self.shapes.get(shape.0 as usize)?;
        if shape_ref.base_keys.len() <= INDEX_THRESHOLD {
            return shape_ref
                .base_keys
                .iter()
                .position(|candidate| candidate.as_utf16() == units);
        }
        if let Some(map) = shape_ref.index.get() {
            return map.get(units).map(|slot| *slot as usize);
        }
        let map: HashMap<PropertyKey, u32> = shape_ref
            .base_keys
            .iter()
            .enumerate()
            .map(|(slot, candidate)| (candidate.clone(), slot as u32))
            .collect();
        let found = map.get(units).map(|slot| *slot as usize);
        let _ = shape_ref.index.set(map);
        found
    }

    /// Materializa sob demanda o índice completo de uma shape de cadeia.
    fn ensure_chain_index(&self, shape: ShapeId) -> bool {
        let Some(shape_ref) = self.shapes.get(shape.0 as usize) else {
            return false;
        };
        if shape_ref.base {
            return false;
        }
        if shape_ref.index.get().is_some() {
            return true;
        }
        let Some(keys) = self.keys(shape) else {
            return false;
        };
        let map = keys
            .into_iter()
            .enumerate()
            .map(|(slot, candidate)| (candidate, slot as u32))
            .collect();
        let _ = shape_ref.index.set(map);
        true
    }

    fn chain_delta_find(&self, shape: ShapeId, stop: ShapeId, key: &PropertyKey) -> Option<usize> {
        let mut current = shape;
        while current != stop {
            let shape_ref = self.shapes.get(current.0 as usize)?;
            if shape_ref.base {
                break;
            }
            if shape_ref.key.as_ref() == Some(key) {
                return Some((shape_ref.len as usize) - 1);
            }
            current = shape_ref.parent?;
        }
        None
    }

    fn chain_delta_find_units(
        &self,
        shape: ShapeId,
        stop: ShapeId,
        units: &[u16],
    ) -> Option<usize> {
        let mut current = shape;
        while current != stop {
            let shape_ref = self.shapes.get(current.0 as usize)?;
            if shape_ref.base {
                break;
            }
            if shape_ref
                .key
                .as_ref()
                .is_some_and(|key| key.as_utf16() == units)
            {
                return Some((shape_ref.len as usize) - 1);
            }
            current = shape_ref.parent?;
        }
        None
    }

    /// Procura o slot de uma chave na shape.
    #[inline]
    pub fn find(&self, shape: ShapeId, key: &PropertyKey) -> Option<usize> {
        let requested_len = self.shapes.get(shape.0 as usize)?.len as usize;
        if requested_len <= INDEX_THRESHOLD {
            let mut current = shape;
            loop {
                let shape_ref = self.shapes.get(current.0 as usize)?;
                if shape_ref.base {
                    return self.base_find(current, key);
                }
                if shape_ref.key.as_ref() == Some(key) {
                    return Some((shape_ref.len as usize) - 1);
                }
                current = shape_ref.parent?;
            }
        }
        let mut current = shape;
        let mut walked = 0usize;
        loop {
            let shape_ref = self.shapes.get(current.0 as usize)?;
            if shape_ref.base {
                if let Some(slot) = self.base_find(current, key) {
                    return Some(slot);
                }
                return self.chain_delta_find(shape, current, key);
            }
            if let Some(map) = shape_ref.index.get() {
                if let Some(slot) = map.get(key) {
                    return Some(*slot as usize);
                }
                return self.chain_delta_find(shape, current, key);
            }
            if walked >= INDEX_DELTA {
                if self.ensure_chain_index(shape) {
                    let shape_ref = self.shapes.get(shape.0 as usize)?;
                    return shape_ref.index.get()?.get(key).map(|slot| *slot as usize);
                }
            }
            walked += 1;
            current = shape_ref.parent?;
        }
    }

    /// Procura o slot de uma chave usando unidades UTF-16 emprestadas.
    ///
    /// Evita alocar uma `PropertyKey` em acessos quentes a propriedades
    /// estáticas.
    #[inline]
    pub fn find_units(&self, shape: ShapeId, units: &[u16]) -> Option<usize> {
        let requested_len = self.shapes.get(shape.0 as usize)?.len as usize;
        if requested_len <= INDEX_THRESHOLD {
            let mut current = shape;
            loop {
                let shape_ref = self.shapes.get(current.0 as usize)?;
                if shape_ref.base {
                    return self.base_find_units(current, units);
                }
                if shape_ref
                    .key
                    .as_ref()
                    .is_some_and(|key| key.as_utf16() == units)
                {
                    return Some((shape_ref.len as usize) - 1);
                }
                current = shape_ref.parent?;
            }
        }
        let mut current = shape;
        let mut walked = 0usize;
        loop {
            let shape_ref = self.shapes.get(current.0 as usize)?;
            if shape_ref.base {
                if let Some(slot) = self.base_find_units(current, units) {
                    return Some(slot);
                }
                return self.chain_delta_find_units(shape, current, units);
            }
            if let Some(map) = shape_ref.index.get() {
                if let Some(slot) = map.get(units) {
                    return Some(*slot as usize);
                }
                return self.chain_delta_find_units(shape, current, units);
            }
            if walked >= INDEX_DELTA {
                if self.ensure_chain_index(shape) {
                    let shape_ref = self.shapes.get(shape.0 as usize)?;
                    return shape_ref.index.get()?.get(units).map(|slot| *slot as usize);
                }
            }
            walked += 1;
            current = shape_ref.parent?;
        }
    }

    /// Procura a chave oculta de ligação `\0<prefix>:<name>` na shape.
    pub fn find_binding_slot(&self, shape: ShapeId, prefix: u16, name: &[u16]) -> Option<usize> {
        let matches = |candidate: &PropertyKey| {
            let units = candidate.as_utf16();
            units.len() == name.len() + 3
                && units[0] == 0
                && units[1] == prefix
                && units[2] == u16::from(b':')
                && &units[3..] == name
        };
        let mut current = shape;
        loop {
            let shape_ref = self.shapes.get(current.0 as usize)?;
            if shape_ref.base {
                return shape_ref.base_keys.iter().position(|key| matches(key));
            }
            if shape_ref.key.as_ref().is_some_and(|key| matches(key)) {
                return Some((shape_ref.len as usize) - 1);
            }
            current = shape_ref.parent?;
        }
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
        if let Some(slot) = self.find(shape, key) {
            return Some((shape, slot, false));
        }
        let (len, has_accessors, cached_next) = {
            let current = self.shapes.get(index)?;
            (
                current.len,
                current.has_accessors,
                current.add_transitions.get(key).copied(),
            )
        };
        if let Some(next) = cached_next {
            let next_shape = self.shapes.get(next.0 as usize)?;
            return Some((next, (next_shape.len as usize) - 1, true));
        }
        let new_len = len.checked_add(1)?;
        let next = ShapeId(u32::try_from(self.shapes.len()).ok()?);
        self.shapes.push(Shape {
            parent: Some(shape),
            key: Some(key.clone()),
            base_keys: Vec::new(),
            base: false,
            len: new_len,
            has_accessors: has_accessors || is_accessor_key(key),
            add_transitions: HashMap::new(),
            delete_transitions: HashMap::new(),
            index: OnceCell::new(),
        });
        self.shapes[index].add_transitions.insert(key.clone(), next);
        Some((next, (new_len as usize) - 1, true))
    }

    /// Remove uma chave criando/reutilizando uma transição de remoção.
    ///
    /// Retorna `(nova_shape, slot_removido)`, ou `None` se a chave não existe.
    pub fn delete_key(&mut self, shape: ShapeId, key: &PropertyKey) -> Option<(ShapeId, usize)> {
        let index = shape.0 as usize;
        let removed_slot = self.find(shape, key)?;
        let cached_next = self.shapes.get(index)?.delete_transitions.get(key).copied();
        if let Some(next) = cached_next {
            return Some((next, removed_slot));
        }
        let mut keys = self.keys(shape)?;
        keys.remove(removed_slot);
        let has_accessors = keys.iter().any(is_accessor_key);
        let next = ShapeId(u32::try_from(self.shapes.len()).ok()?);
        self.shapes.push(Shape::base(keys, has_accessors));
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
