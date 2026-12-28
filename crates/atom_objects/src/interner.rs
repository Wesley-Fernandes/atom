use std::collections::HashMap;

use atom_gc::{GcError, RootGuard, RootSet};
use atom_value::Value;

use crate::string::{alloc_string, string_units};
use crate::{JsHeap, ObjectError};

struct Interned {
    value: Value,
    _guard: RootGuard,
}

/// Tabela de internamento de strings.
///
/// Cada string internada fica presa ao `RootSet` por um `RootGuard`, então
/// sobrevive a coletas mesmo sem handle do chamador. Soltar o `StringInterner`
/// libera essas raízes.
pub struct StringInterner {
    roots: RootSet,
    entries: HashMap<Vec<u16>, Interned>,
}

impl StringInterner {
    /// Cria uma tabela de internamento ligada ao conjunto de raízes dado.
    pub fn new(roots: &RootSet) -> Self {
        Self {
            roots: roots.clone(),
            entries: HashMap::new(),
        }
    }

    /// Interna uma sequência de unidades UTF-16 e retorna o `Value` canônico.
    pub fn intern_units(&mut self, heap: &mut JsHeap, units: &[u16]) -> Result<Value, GcError> {
        if let Some(entry) = self.entries.get(units) {
            return Ok(entry.value);
        }
        let key = units.to_vec();
        let value = alloc_string(heap, &key)?;
        let guard = self.roots.pin(value);
        self.entries.insert(
            key,
            Interned {
                value,
                _guard: guard,
            },
        );
        Ok(value)
    }

    /// Achata a string (se necessário) e a interna pelo conteúdo.
    pub fn intern_string(&mut self, heap: &mut JsHeap, value: Value) -> Result<Value, ObjectError> {
        let units = string_units(heap, value)?;
        self.intern_units(heap, &units).map_err(ObjectError::from)
    }

    /// Número de strings internadas.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Retorna `true` se a tabela está vazia.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Retorna `true` se a sequência já está internada.
    pub fn contains(&self, units: &[u16]) -> bool {
        self.entries.contains_key(units)
    }
}

impl std::fmt::Debug for StringInterner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StringInterner")
            .field("entries", &self.entries.len())
            .finish()
    }
}
