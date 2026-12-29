use atom_gc::{GcError, Tracer, write_ref};
use atom_value::{CellId, Value};

use crate::{HeapCell, JsHeap, ObjectError, PropertyKey, ShapeId, ShapeTable};

/// Dados de um objeto comum: shape atual e valores dos slots.
#[derive(Debug)]
pub struct ObjectData {
    shape: ShapeId,
    properties: Vec<Value>,
}

impl ObjectData {
    pub(crate) fn new() -> Self {
        Self {
            shape: ShapeId::ROOT,
            properties: Vec::new(),
        }
    }

    /// Cria um `ObjectData` vazio.
    pub fn empty() -> Self {
        Self::new()
    }

    /// Shape atual do objeto.
    pub fn shape(&self) -> ShapeId {
        self.shape
    }

    /// Valores das propriedades na ordem dos slots da shape.
    pub fn values(&self) -> &[Value] {
        &self.properties
    }

    pub(crate) fn values_mut(&mut self) -> &mut Vec<Value> {
        &mut self.properties
    }

    pub(crate) fn set_shape(&mut self, shape: ShapeId) {
        self.shape = shape;
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer) {
        for &value in &self.properties {
            tracer.mark_value(value);
        }
    }
}

fn object_cell(value: Value) -> Result<CellId, ObjectError> {
    value.as_cell().ok_or(ObjectError::NotObject)
}

fn object_data(heap: &JsHeap, value: Value) -> Result<&ObjectData, ObjectError> {
    let cell = object_cell(value)?;
    match heap.get(cell).map(|cell| cell.data()) {
        Some(HeapCell::Object(object)) => Ok(object),
        _ => Err(ObjectError::NotObject),
    }
}

fn object_data_mut(heap: &mut JsHeap, value: Value) -> Result<&mut ObjectData, ObjectError> {
    let cell = object_cell(value)?;
    match heap.get_mut(cell).map(|cell| cell.data_mut()) {
        Some(HeapCell::Object(object)) => Ok(object),
        _ => Err(ObjectError::NotObject),
    }
}

/// Aloca um objeto vazio com a shape raiz.
pub fn alloc_object(heap: &mut JsHeap) -> Result<Value, GcError> {
    heap.alloc(HeapCell::Object(ObjectData::new()))
}

/// Lê uma propriedade própria do objeto.
pub fn object_get(
    heap: &JsHeap,
    shapes: &ShapeTable,
    object: Value,
    key: &PropertyKey,
) -> Option<Value> {
    let data = object_data(heap, object).ok()?;
    let slot = shapes.find(data.shape(), key)?;
    data.values().get(slot).copied()
}

/// Shape atual de um objeto ou dos named properties de um array.
pub fn object_shape_id(heap: &JsHeap, object: Value) -> Option<ShapeId> {
    let cell = object.as_cell()?;
    match heap.get(cell)?.data() {
        HeapCell::Object(data) => Some(data.shape()),
        HeapCell::Array(data) => Some(data.props().shape()),
        _ => None,
    }
}

/// Lê um slot próprio após validar que a shape ainda é a esperada.
pub fn object_get_slot(
    heap: &JsHeap,
    object: Value,
    expected_shape: ShapeId,
    slot: usize,
) -> Option<Value> {
    let cell = object.as_cell()?;
    match heap.get(cell)?.data() {
        HeapCell::Object(data) if data.shape() == expected_shape => {
            data.values().get(slot).copied()
        }
        HeapCell::Array(data) if data.props().shape() == expected_shape => {
            data.props().values().get(slot).copied()
        }
        _ => None,
    }
}

/// Escreve um slot próprio após validar a shape, aplicando a barreira do GC.
pub fn object_set_slot(
    heap: &mut JsHeap,
    object: Value,
    expected_shape: ShapeId,
    slot: usize,
    value: Value,
) -> bool {
    let Some(cell) = object.as_cell() else {
        return false;
    };
    let Some(cell) = heap.get_mut(cell) else {
        return false;
    };
    let data = match cell.data_mut() {
        HeapCell::Object(data) => data,
        HeapCell::Array(data) => data.props_mut(),
        _ => return false,
    };
    if data.shape() != expected_shape {
        return false;
    }
    let Some(target) = data.values_mut().get_mut(slot) else {
        return false;
    };
    write_ref(target, value);
    true
}

/// Retorna `true` se o objeto tem a propriedade própria.
pub fn object_has_own(
    heap: &JsHeap,
    shapes: &ShapeTable,
    object: Value,
    key: &PropertyKey,
) -> bool {
    object_data(heap, object)
        .ok()
        .and_then(|data| shapes.find(data.shape(), key))
        .is_some()
}

/// Define uma propriedade própria, criando ou reutilizando shapes e slots.
///
/// A escrita do slot sempre passa por `write_ref` (write barrier do heap).
pub fn object_set(
    heap: &mut JsHeap,
    shapes: &mut ShapeTable,
    object: Value,
    key: PropertyKey,
    value: Value,
) -> Result<(), ObjectError> {
    let current_shape = {
        let data = object_data(heap, object)?;
        data.shape()
    };
    if !shapes.contains(current_shape) {
        return Err(ObjectError::InvalidShape);
    }
    let (new_shape, slot, added) = shapes
        .insert_key(current_shape, &key)
        .ok_or(ObjectError::InvalidShape)?;
    let data = object_data_mut(heap, object)?;
    data.set_shape(new_shape);
    if added {
        data.values_mut().push(Value::UNDEFINED);
    }
    let slot_ref = data
        .values_mut()
        .get_mut(slot)
        .ok_or(ObjectError::InvalidShape)?;
    write_ref(slot_ref, value);
    Ok(())
}

/// Remove uma propriedade própria; retorna `true` se ela existia.
pub fn object_delete(
    heap: &mut JsHeap,
    shapes: &mut ShapeTable,
    object: Value,
    key: &PropertyKey,
) -> Result<bool, ObjectError> {
    let data = object_data(heap, object)?;
    let current_shape = data.shape();
    if !shapes.contains(current_shape) {
        return Err(ObjectError::InvalidShape);
    }
    let Some((new_shape, removed_slot)) = shapes.delete_key(current_shape, key) else {
        return Ok(false);
    };
    let data = object_data_mut(heap, object)?;
    data.set_shape(new_shape);
    if removed_slot < data.values().len() {
        data.values_mut().remove(removed_slot);
    }
    Ok(true)
}

/// Lista as chaves próprias na ordem ECMAScript `[[OwnPropertyKeys]]`:
/// índices de array em ordem numérica crescente, depois as demais chaves de
/// string na ordem de inserção (símbolos ainda não existem nesta fase).
pub fn object_own_keys(
    heap: &JsHeap,
    shapes: &ShapeTable,
    object: Value,
) -> Result<Vec<PropertyKey>, ObjectError> {
    let data = object_data(heap, object)?;
    let keys = shapes.keys(data.shape()).ok_or(ObjectError::InvalidShape)?;
    let mut indexed: Vec<(u32, PropertyKey)> = Vec::new();
    let mut named: Vec<PropertyKey> = Vec::new();
    for key in &keys {
        if let Some(index) = key.array_index() {
            indexed.push((index, key.clone()));
        } else {
            named.push(key.clone());
        }
    }
    indexed.sort_by_key(|(index, _)| *index);
    let mut result: Vec<PropertyKey> = indexed.into_iter().map(|(_, key)| key).collect();
    result.extend(named);
    Ok(result)
}
