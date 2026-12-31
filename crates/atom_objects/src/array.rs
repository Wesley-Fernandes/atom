use std::collections::BTreeMap;

use atom_gc::{GcError, Relocator, Tracer, write_ref};
use atom_value::{CellId, Value};

use crate::{HeapCell, JsHeap, ObjectData, ObjectError, PropertyKey, ShapeTable};

/// Tipo de armazenamento dos elementos de um array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementsKind {
    /// Elementos inteiros `int32` (ou buracos).
    Int32,
    /// Elementos `f64` (ou buracos); transição irreversível a partir de `Int32`.
    Double,
    /// Elementos `Value` genéricos (ou `Value::EMPTY` como buraco).
    Generic,
}

#[derive(Debug)]
enum ArrayElements {
    Int32(Vec<Option<i32>>),
    Double(Vec<Option<f64>>),
    Generic(Vec<Value>),
}

/// Distância a partir da qual um índice muito alto passa o array para o modo
/// esparso, em vez de crescer o vetor denso.
const SPARSE_GAP: u32 = 1024;

/// Dados de um array: tipo dos elementos, flag de buracos, comprimento e
/// armazenamento denso até o último índice escrito (ou esparso quando há
/// buracos grandes).
#[derive(Debug)]
pub struct ArrayData {
    kind: ElementsKind,
    holey: bool,
    length: u32,
    elements: ArrayElements,
    sparse: Option<BTreeMap<u32, Value>>,
    props: ObjectData,
}

fn value_kind(value: Value) -> ElementsKind {
    if value.is_int32() {
        ElementsKind::Int32
    } else if value.is_double() {
        ElementsKind::Double
    } else {
        ElementsKind::Generic
    }
}

fn next_kind(current: ElementsKind, incoming: ElementsKind) -> ElementsKind {
    if current == ElementsKind::Generic || incoming == ElementsKind::Generic {
        ElementsKind::Generic
    } else if current == ElementsKind::Double || incoming == ElementsKind::Double {
        ElementsKind::Double
    } else {
        ElementsKind::Int32
    }
}

fn grow_optional<T: Clone>(
    slots: &mut Vec<Option<T>>,
    target_len: usize,
) -> Result<(), ObjectError> {
    if target_len > slots.len() {
        slots
            .try_reserve(target_len - slots.len())
            .map_err(|_| ObjectError::OutOfMemory)?;
        slots.resize(target_len, None);
    }
    Ok(())
}

fn grow_generic(slots: &mut Vec<Value>, target_len: usize) -> Result<(), ObjectError> {
    if target_len > slots.len() {
        slots
            .try_reserve(target_len - slots.len())
            .map_err(|_| ObjectError::OutOfMemory)?;
        slots.resize(target_len, Value::EMPTY);
    }
    Ok(())
}

impl ArrayData {
    pub(crate) fn new() -> Self {
        Self {
            kind: ElementsKind::Int32,
            holey: false,
            length: 0,
            elements: ArrayElements::Int32(Vec::new()),
            sparse: None,
            props: ObjectData::new(),
        }
    }

    /// Tipo atual dos elementos.
    pub fn kind(&self) -> ElementsKind {
        self.kind
    }

    /// Retorna `true` se o array tem ou já teve buracos.
    pub fn is_holey(&self) -> bool {
        self.holey
    }

    /// Comprimento lógico do array.
    pub fn length(&self) -> u32 {
        self.length
    }

    fn storage_len(&self) -> usize {
        match &self.elements {
            ArrayElements::Int32(slots) => slots.len(),
            ArrayElements::Double(slots) => slots.len(),
            ArrayElements::Generic(slots) => slots.len(),
        }
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer) {
        if let Some(sparse) = &self.sparse {
            for &value in sparse.values() {
                tracer.mark_value(value);
            }
        }
        if let ArrayElements::Generic(slots) = &self.elements {
            for &value in slots {
                tracer.mark_value(value);
            }
        }
        self.props.trace(tracer);
    }

    pub(crate) fn update_refs(&mut self, relocator: &Relocator) {
        if let Some(sparse) = &mut self.sparse {
            for value in sparse.values_mut() {
                *value = relocator.resolve_value(*value);
            }
        }
        if let ArrayElements::Generic(slots) = &mut self.elements {
            for value in slots {
                if !value.is_empty() {
                    *value = relocator.resolve_value(*value);
                }
            }
        }
        self.props.update_refs(relocator);
    }

    pub(crate) fn props(&self) -> &ObjectData {
        &self.props
    }

    pub(crate) fn props_mut(&mut self) -> &mut ObjectData {
        &mut self.props
    }

    pub(crate) fn get(&self, index: u32) -> Option<Value> {
        if index >= self.length {
            return None;
        }
        if let Some(sparse) = &self.sparse {
            return sparse
                .get(&index)
                .copied()
                .filter(|value| !value.is_empty());
        }
        let index = index as usize;
        match &self.elements {
            ArrayElements::Int32(slots) => slots.get(index).copied().flatten().map(Value::from_i32),
            ArrayElements::Double(slots) => {
                slots.get(index).copied().flatten().map(Value::from_f64)
            }
            ArrayElements::Generic(slots) => {
                slots.get(index).copied().filter(|value| !value.is_empty())
            }
        }
    }

    fn transition(&mut self, kind: ElementsKind) -> Result<(), ObjectError> {
        if kind == self.kind {
            return Ok(());
        }
        match (self.kind, kind) {
            (ElementsKind::Int32, ElementsKind::Double | ElementsKind::Generic)
            | (ElementsKind::Double, ElementsKind::Generic) => {}
            // Double nunca volta para Int32; Generic nunca volta para
            // Double/Int32; esses pares não são produzidos por `next_kind`.
            _ => return Err(ObjectError::InvalidValue),
        }
        let old = std::mem::replace(&mut self.elements, ArrayElements::Int32(Vec::new()));
        let new = match (old, kind) {
            (ArrayElements::Int32(slots), ElementsKind::Double) => {
                let mut out = Vec::new();
                out.try_reserve_exact(slots.len())
                    .map_err(|_| ObjectError::OutOfMemory)?;
                for slot in slots {
                    out.push(slot.map(f64::from));
                }
                ArrayElements::Double(out)
            }
            (ArrayElements::Int32(slots), ElementsKind::Generic) => {
                let mut out = Vec::new();
                out.try_reserve_exact(slots.len())
                    .map_err(|_| ObjectError::OutOfMemory)?;
                for slot in slots {
                    out.push(match slot {
                        Some(value) => Value::from_i32(value),
                        None => Value::EMPTY,
                    });
                }
                ArrayElements::Generic(out)
            }
            (ArrayElements::Double(slots), ElementsKind::Generic) => {
                let mut out = Vec::new();
                out.try_reserve_exact(slots.len())
                    .map_err(|_| ObjectError::OutOfMemory)?;
                for slot in slots {
                    out.push(match slot {
                        Some(value) => Value::from_f64(value),
                        None => Value::EMPTY,
                    });
                }
                ArrayElements::Generic(out)
            }
            _ => return Err(ObjectError::InvalidValue),
        };
        self.elements = new;
        self.kind = kind;
        Ok(())
    }

    pub(crate) fn set(&mut self, index: u32, value: Value) -> Result<(), ObjectError> {
        if value.is_empty() {
            let _ = self.delete(index);
            return Ok(());
        }
        let new_length = index.checked_add(1).ok_or(ObjectError::LengthOverflow)?;
        let old_length = self.length;
        if index > old_length || (index as usize) > self.storage_len() {
            self.holey = true;
        }
        if let Some(sparse) = &mut self.sparse {
            sparse.insert(index, value);
            if index >= old_length {
                self.length = new_length;
            }
            return Ok(());
        }
        if index >= self.storage_len() as u32 + SPARSE_GAP {
            let mut sparse = BTreeMap::new();
            for current in 0..self.length {
                if let Some(existing) = self.get(current) {
                    sparse.insert(current, existing);
                }
            }
            sparse.insert(index, value);
            self.elements = ArrayElements::Int32(Vec::new());
            self.kind = ElementsKind::Generic;
            self.sparse = Some(sparse);
            self.holey = true;
            if index >= old_length {
                self.length = new_length;
            }
            return Ok(());
        }
        let target_kind = next_kind(self.kind, value_kind(value));
        self.transition(target_kind)?;
        let target_len = new_length as usize;
        match &mut self.elements {
            ArrayElements::Int32(slots) => {
                grow_optional(slots, target_len)?;
                let int = value.as_int32().ok_or(ObjectError::InvalidValue)?;
                slots[index as usize] = Some(int);
            }
            ArrayElements::Double(slots) => {
                grow_optional(slots, target_len)?;
                let number = value.as_f64().map_err(|_| ObjectError::InvalidValue)?;
                slots[index as usize] = Some(number);
            }
            ArrayElements::Generic(slots) => {
                grow_generic(slots, target_len)?;
                let slot = slots
                    .get_mut(index as usize)
                    .ok_or(ObjectError::OutOfMemory)?;
                write_ref(slot, value);
            }
        }
        if index >= old_length {
            self.length = new_length;
        }
        Ok(())
    }

    pub(crate) fn delete(&mut self, index: u32) -> bool {
        if index >= self.length {
            return false;
        }
        self.holey = true;
        if let Some(sparse) = &mut self.sparse {
            sparse.remove(&index);
            return true;
        }
        let index = index as usize;
        match &mut self.elements {
            ArrayElements::Int32(slots) => {
                if let Some(slot) = slots.get_mut(index) {
                    *slot = None;
                }
            }
            ArrayElements::Double(slots) => {
                if let Some(slot) = slots.get_mut(index) {
                    *slot = None;
                }
            }
            ArrayElements::Generic(slots) => {
                if let Some(slot) = slots.get_mut(index) {
                    *slot = Value::EMPTY;
                }
            }
        }
        true
    }

    pub(crate) fn set_length(&mut self, new_length: u32) {
        if new_length < self.length {
            self.length = new_length;
            let target = new_length as usize;
            match &mut self.elements {
                ArrayElements::Int32(slots) => slots.truncate(target),
                ArrayElements::Double(slots) => slots.truncate(target),
                ArrayElements::Generic(slots) => slots.truncate(target),
            }
            if let Some(sparse) = &mut self.sparse {
                sparse.retain(|&key, _| (key as usize) < target);
            }
        } else if new_length > self.length {
            self.length = new_length;
            if self.storage_len() < new_length as usize {
                self.holey = true;
            }
        }
    }
}

fn array_cell(value: Value) -> Result<CellId, ObjectError> {
    value.as_cell().ok_or(ObjectError::NotArray)
}

fn array_data(heap: &JsHeap, value: Value) -> Result<&ArrayData, ObjectError> {
    let cell = array_cell(value)?;
    match heap.data(cell) {
        Some(HeapCell::Array(array)) => Ok(array),
        _ => Err(ObjectError::NotArray),
    }
}

fn array_data_mut(heap: &mut JsHeap, value: Value) -> Result<&mut ArrayData, ObjectError> {
    let cell = array_cell(value)?;
    match heap.data_mut(cell) {
        Some(HeapCell::Array(array)) => Ok(array),
        _ => Err(ObjectError::NotArray),
    }
}

/// Aloca um array vazio (`ElementsKind::Int32`, sem buracos, length 0).
pub fn alloc_array(heap: &mut JsHeap) -> Result<Value, GcError> {
    heap.alloc(HeapCell::Array(ArrayData::new()))
}

/// Lê um elemento; retorna `None` para índice fora do comprimento ou buraco.
pub fn array_get(heap: &JsHeap, array: Value, index: u32) -> Option<Value> {
    array_data(heap, array).ok()?.get(index)
}

/// Define um elemento, aplicando as transições de tipo e marcando buracos.
pub fn array_set(
    heap: &mut JsHeap,
    array: Value,
    index: u32,
    value: Value,
) -> Result<(), ObjectError> {
    array_data_mut(heap, array)?.set(index, value)
}

/// Remove um elemento (vira buraco), sem alterar `length`.
/// Retorna `false` se o índice está fora do comprimento.
pub fn array_delete(heap: &mut JsHeap, array: Value, index: u32) -> Result<bool, ObjectError> {
    Ok(array_data_mut(heap, array)?.delete(index))
}

/// Ajusta o comprimento lógico do array.
pub fn array_set_length(heap: &mut JsHeap, array: Value, length: u32) -> Result<(), ObjectError> {
    array_data_mut(heap, array)?.set_length(length);
    Ok(())
}

/// Comprimento lógico do array, se o valor for array.
pub fn array_length(heap: &JsHeap, array: Value) -> Option<u32> {
    array_data(heap, array).ok().map(ArrayData::length)
}

/// Tipo atual dos elementos, se o valor for array.
pub fn array_kind(heap: &JsHeap, array: Value) -> Option<ElementsKind> {
    array_data(heap, array).ok().map(ArrayData::kind)
}

/// Retorna `Some(holey)` se o valor for array.
pub fn array_is_holey(heap: &JsHeap, array: Value) -> Option<bool> {
    array_data(heap, array).ok().map(ArrayData::is_holey)
}

/// Lê uma propriedade nomeada (não indexada) do array.
pub fn array_get_named(
    heap: &JsHeap,
    shapes: &ShapeTable,
    array: Value,
    key: &PropertyKey,
) -> Option<Value> {
    let data = array_data(heap, array).ok()?;
    let props = data.props();
    if props.is_dictionary() {
        return props.dictionary_get(key);
    }
    let slot = shapes.find(props.shape(), key)?;
    props.slot_get(slot)
}

/// Define uma propriedade nomeada (não indexada) do array.
pub fn array_set_named(
    heap: &mut JsHeap,
    shapes: &mut ShapeTable,
    array: Value,
    key: PropertyKey,
    value: Value,
) -> Result<(), ObjectError> {
    {
        let data = array_data(heap, array)?;
        if data.props().is_dictionary() {
            let data = array_data_mut(heap, array)?;
            data.props_mut().dictionary_set(key, value);
            return Ok(());
        }
    }
    let current_shape = {
        let data = array_data(heap, array)?;
        data.props().shape()
    };
    if !shapes.contains(current_shape) {
        return Err(ObjectError::InvalidShape);
    }
    let (new_shape, slot, added) = shapes
        .insert_key(current_shape, &key)
        .ok_or(ObjectError::InvalidShape)?;
    let data = array_data_mut(heap, array)?;
    data.props_mut().set_shape(new_shape);
    if added {
        let pushed = data.props_mut().slot_push(Value::UNDEFINED);
        debug_assert_eq!(pushed, slot);
    }
    if !data.props_mut().slot_set(slot, value) {
        return Err(ObjectError::InvalidShape);
    }
    Ok(())
}

/// Remove uma propriedade nomeada do array.
pub fn array_delete_named(
    heap: &mut JsHeap,
    shapes: &mut ShapeTable,
    array: Value,
    key: &PropertyKey,
) -> Result<bool, ObjectError> {
    if array_data(heap, array)?.props().is_dictionary() {
        let data = array_data_mut(heap, array)?;
        return Ok(data.props_mut().dictionary_delete(key));
    }
    let current_shape = {
        let data = array_data(heap, array)?;
        data.props().shape()
    };
    if !shapes.contains(current_shape) {
        return Err(ObjectError::InvalidShape);
    }
    let Some((new_shape, removed_slot)) = shapes.delete_key(current_shape, key) else {
        return Ok(false);
    };
    let data = array_data_mut(heap, array)?;
    data.props_mut().set_shape(new_shape);
    data.props_mut().slot_remove(removed_slot);
    let deletes = data.props().deletes().saturating_add(1);
    data.props_mut().set_deletes(deletes);
    if deletes >= 8 {
        data.props_mut().convert_to_dictionary(shapes);
    }
    Ok(true)
}

/// Lista as chaves nomeadas do array em ordem de inserção.
pub fn array_named_keys(
    heap: &JsHeap,
    shapes: &ShapeTable,
    array: Value,
) -> Result<Vec<PropertyKey>, ObjectError> {
    let data = array_data(heap, array)?;
    if let Some(entries) = data.props().dictionary_entries() {
        return Ok(entries.iter().map(|(key, _)| *key).collect());
    }
    let keys = shapes
        .keys(data.props().shape())
        .ok_or(ObjectError::InvalidShape)?;
    Ok(keys)
}
