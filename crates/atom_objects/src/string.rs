use atom_gc::{GcError, Relocator, Tracer};
use atom_value::{CellId, Value};

use crate::{HeapCell, JsHeap, ObjectError};

/// Dados de uma string JavaScript (linear ou rope).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StringData {
    Linear(LinearString),
    Rope {
        left: CellId,
        right: CellId,
        length: usize,
    },
}

/// Armazenamento compacto de uma string linear.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LinearStorage {
    /// Unidades `0x00..=0xFF` guardadas em bytes.
    Latin1(Vec<u8>),
    /// Unidades UTF-16, incluindo surrogates isolados.
    Utf16(Vec<u16>),
}

/// String linear imutável com comprimento em unidades UTF-16.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LinearString {
    length: usize,
    storage: LinearStorage,
}

impl LinearString {
    /// Cria uma string linear preservando exatamente as unidades dadas.
    pub fn from_units(units: &[u16]) -> Self {
        let storage = if units.iter().all(|&unit| unit <= 0xFF) {
            LinearStorage::Latin1(units.iter().map(|&unit| unit as u8).collect())
        } else {
            LinearStorage::Utf16(units.to_vec())
        };
        Self {
            length: units.len(),
            storage,
        }
    }

    /// Comprimento em unidades UTF-16.
    pub fn len(&self) -> usize {
        self.length
    }

    /// Retorna `true` se a string não tem unidades.
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Armazenamento interno (Latin-1 ou UTF-16).
    pub fn storage(&self) -> &LinearStorage {
        &self.storage
    }

    pub(crate) fn push_units(&self, out: &mut Vec<u16>) {
        match &self.storage {
            LinearStorage::Latin1(bytes) => out.extend(bytes.iter().map(|&byte| u16::from(byte))),
            LinearStorage::Utf16(units) => out.extend_from_slice(units),
        }
    }

    /// Unidade UTF-16 em uma posição, sem achatar nem copiar.
    #[inline]
    pub fn unit_at(&self, index: usize) -> Option<u16> {
        match &self.storage {
            LinearStorage::Latin1(bytes) => bytes.get(index).map(|&byte| u16::from(byte)),
            LinearStorage::Utf16(units) => units.get(index).copied(),
        }
    }
}

impl StringData {
    /// Cria uma string linear a partir de unidades UTF-16.
    pub fn from_units(units: &[u16]) -> Self {
        Self::Linear(LinearString::from_units(units))
    }

    /// Comprimento em unidades UTF-16.
    pub fn len(&self) -> usize {
        match self {
            Self::Linear(linear) => linear.len(),
            Self::Rope { length, .. } => *length,
        }
    }

    /// Retorna `true` se a string é vazia.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Retorna `true` se a representação é um nó rope.
    pub fn is_rope(&self) -> bool {
        matches!(self, Self::Rope { .. })
    }

    /// Retorna `true` se a string linear está em Latin-1.
    pub fn is_latin1(&self) -> bool {
        matches!(self, Self::Linear(linear) if matches!(linear.storage(), LinearStorage::Latin1(_)))
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer) {
        if let Self::Rope { left, right, .. } = self {
            tracer.mark(*left);
            tracer.mark(*right);
        }
    }

    pub(crate) fn update_refs(&mut self, relocator: &Relocator) {
        if let Self::Rope { left, right, .. } = self {
            *left = relocator.resolve(*left);
            *right = relocator.resolve(*right);
        }
    }
}

fn string_data(heap: &JsHeap, value: Value) -> Result<&StringData, ObjectError> {
    let cell = value.as_cell().ok_or(ObjectError::NotString)?;
    match heap.get(cell).map(|cell| cell.data()) {
        Some(HeapCell::String(data)) => Ok(data),
        _ => Err(ObjectError::NotString),
    }
}

/// Aloca uma string linear a partir de unidades UTF-16.
pub fn alloc_string(heap: &mut JsHeap, units: &[u16]) -> Result<Value, GcError> {
    heap.alloc(HeapCell::String(StringData::from_units(units)))
}

/// Comprimento em unidades UTF-16 de uma string, se o valor for string.
pub fn string_len(heap: &JsHeap, value: Value) -> Option<usize> {
    string_data(heap, value).ok().map(StringData::len)
}

/// Concatena duas strings criando um nó rope (sem achatar).
///
/// Strings vazias são atalho para a outra ponta. O comprimento é a soma e os
/// filhos ficam referenciados por `CellId`, então a travessia do GC os mantém
/// vivos enquanto o rope estiver alcançável.
pub fn concat_strings(heap: &mut JsHeap, left: Value, right: Value) -> Result<Value, ObjectError> {
    let left_cell = left.as_cell().ok_or(ObjectError::NotString)?;
    let right_cell = right.as_cell().ok_or(ObjectError::NotString)?;
    let left_len = string_data(heap, left)?.len();
    let right_len = string_data(heap, right)?.len();
    if left_len == 0 {
        return Ok(right);
    }
    if right_len == 0 {
        return Ok(left);
    }
    let length = left_len
        .checked_add(right_len)
        .ok_or(ObjectError::LengthOverflow)?;
    let data = StringData::Rope {
        left: left_cell,
        right: right_cell,
        length,
    };
    heap.alloc(HeapCell::String(data))
        .map_err(ObjectError::from)
}

/// Lê uma unidade UTF-16 sem achatar: desce no rope comparando o comprimento
/// da ponta esquerda, com laço iterativo (sem recursão).
pub fn string_unit_at(heap: &JsHeap, value: Value, index: usize) -> Option<u16> {
    let mut cell = value.as_cell()?;
    let mut position = index;
    loop {
        match heap.get(cell)?.data() {
            HeapCell::String(StringData::Linear(linear)) => return linear.unit_at(position),
            HeapCell::String(StringData::Rope { left, right, length }) => {
                if position >= *length {
                    return None;
                }
                let left_len = match heap.get(*left)?.data() {
                    HeapCell::String(data) => data.len(),
                    _ => return None,
                };
                if position < left_len {
                    cell = *left;
                } else {
                    position -= left_len;
                    cell = *right;
                }
            }
            _ => return None,
        }
    }
}

/// Achata a string e devolve suas unidades UTF-16 na ordem correta.
///
/// Usa uma pilha explícita para suportar ropes profundos sem estourar a pilha
/// nativa. Surrogates isolados são preservados.
pub fn string_units(heap: &JsHeap, value: Value) -> Result<Vec<u16>, ObjectError> {
    let root = value.as_cell().ok_or(ObjectError::NotString)?;
    let root_data = match heap.get(root).map(|cell| cell.data()) {
        Some(HeapCell::String(data)) => data,
        _ => return Err(ObjectError::NotString),
    };
    let mut out = Vec::with_capacity(root_data.len());
    let mut stack = vec![root];
    while let Some(cell) = stack.pop() {
        let data = match heap.get(cell).map(|cell| cell.data()) {
            Some(HeapCell::String(data)) => data,
            _ => return Err(ObjectError::NotString),
        };
        match data {
            StringData::Linear(linear) => linear.push_units(&mut out),
            StringData::Rope { left, right, .. } => {
                stack.push(*right);
                stack.push(*left);
            }
        }
    }
    Ok(out)
}
