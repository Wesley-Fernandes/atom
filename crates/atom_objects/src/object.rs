use atom_gc::{GcError, Relocator, Tracer, write_ref};
use atom_value::{CellId, Value};

use crate::{FunctionData, HeapCell, JsHeap, ObjectError, PropertyKey, ShapeId, ShapeTable};

/// Quantidade de slots guardados dentro do próprio objeto.
const INLINE_SLOTS: usize = 4;
/// Remoções seguidas antes de o objeto virar dicionário.
const DICT_DELETE_THRESHOLD: u16 = 8;

/// Dados de um objeto comum.
///
/// O layout segue o documento da fase 2: cabeçalho da célula, shape, alguns
/// slots dentro do objeto (`inline`) e um vetor externo para o excedente.
/// Depois de muitas remoções o objeto passa para modo dicionário (lista de
/// pares chave/valor na ordem de inserção), para que apagar e recriar
/// propriedades não crie shapes sem limite.
#[derive(Debug)]
pub struct ObjectData {
    shape: ShapeId,
    inline: [Value; INLINE_SLOTS],
    inline_len: u8,
    overflow: Vec<Value>,
    dictionary: Option<Vec<(PropertyKey, Value)>>,
    deletes: u16,
}

impl ObjectData {
    pub(crate) fn new() -> Self {
        Self {
            shape: ShapeId::ROOT,
            inline: [Value::UNDEFINED; INLINE_SLOTS],
            inline_len: 0,
            overflow: Vec::new(),
            dictionary: None,
            deletes: 0,
        }
    }

    /// Cria um `ObjectData` vazio.
    pub fn empty() -> Self {
        Self::new()
    }

    /// Shape atual do objeto (ou `ShapeId::ROOT` em modo dicionário).
    #[inline]
    pub fn shape(&self) -> ShapeId {
        self.shape
    }

    /// Retorna `true` se o objeto está em modo dicionário.
    #[inline]
    pub fn is_dictionary(&self) -> bool {
        self.dictionary.is_some()
    }

    /// Número de propriedades guardadas em slots (fora do modo dicionário).
    pub fn slot_len(&self) -> usize {
        usize::from(self.inline_len) + self.overflow.len()
    }

    /// Valores das propriedades na ordem dos slots (cópia; para testes e
    /// inspeção).
    pub fn values(&self) -> Vec<Value> {
        if let Some(dict) = &self.dictionary {
            return dict.iter().map(|(_, value)| *value).collect();
        }
        let mut out = Vec::with_capacity(self.slot_len());
        out.extend_from_slice(&self.inline[..usize::from(self.inline_len)]);
        out.extend_from_slice(&self.overflow);
        out
    }

    /// Lê o valor de um slot pelo índice da shape.
    #[inline]
    pub fn slot_get(&self, slot: usize) -> Option<Value> {
        let inline_len = usize::from(self.inline_len);
        if slot < inline_len {
            Some(self.inline[slot])
        } else {
            self.overflow.get(slot - inline_len).copied()
        }
    }

    /// Escreve um valor em um slot existente, aplicando a barreira do GC.
    #[inline]
    pub(crate) fn slot_set(&mut self, slot: usize, value: Value) -> bool {
        let inline_len = usize::from(self.inline_len);
        let target = if slot < inline_len {
            &mut self.inline[slot]
        } else {
            match self.overflow.get_mut(slot - inline_len) {
                Some(target) => target,
                None => return false,
            }
        };
        write_ref(target, value);
        true
    }

    /// Acrescenta um slot novo (na ordem de inserção) com `undefined`.
    pub(crate) fn slot_push(&mut self, value: Value) -> usize {
        let inline_len = usize::from(self.inline_len);
        if inline_len < INLINE_SLOTS {
            let slot = inline_len;
            write_ref(&mut self.inline[slot], value);
            self.inline_len += 1;
            slot
        } else {
            self.overflow.push(value);
            INLINE_SLOTS + self.overflow.len() - 1
        }
    }

    /// Remove um slot, deslocando os seguintes.
    pub(crate) fn slot_remove(&mut self, slot: usize) -> Option<Value> {
        let inline_len = usize::from(self.inline_len);
        if slot < inline_len {
            let removed = std::mem::replace(&mut self.inline[slot], Value::UNDEFINED);
            for index in slot + 1..inline_len {
                self.inline[index - 1] = self.inline[index];
            }
            self.inline[inline_len - 1] = Value::UNDEFINED;
            self.inline_len -= 1;
            // O último do overflow (se houver) passa a ocupar o slot inline
            // que ficou livre no fim.
            if !self.overflow.is_empty() && usize::from(self.inline_len) < INLINE_SLOTS {
                let moved = self.overflow.remove(0);
                let at = usize::from(self.inline_len);
                write_ref(&mut self.inline[at], moved);
                self.inline_len += 1;
            }
            Some(removed)
        } else {
            let index = slot - inline_len;
            (index < self.overflow.len()).then(|| self.overflow.remove(index))
        }
    }

    pub(crate) fn set_shape(&mut self, shape: ShapeId) {
        self.shape = shape;
    }

    pub(crate) fn set_deletes(&mut self, deletes: u16) {
        self.deletes = deletes;
    }

    pub(crate) fn deletes(&self) -> u16 {
        self.deletes
    }

    pub(crate) fn dictionary_entries(&self) -> Option<&[(PropertyKey, Value)]> {
        self.dictionary.as_deref()
    }

    pub(crate) fn dictionary_get(&self, key: &PropertyKey) -> Option<Value> {
        let entries = self.dictionary.as_deref()?;
        entries
            .iter()
            .find(|(candidate, _)| candidate.id() == key.id())
            .map(|(_, value)| *value)
    }

    pub(crate) fn dictionary_set(&mut self, key: PropertyKey, value: Value) {
        if let Some(entries) = self.dictionary.as_mut() {
            if let Some((_, slot)) = entries
                .iter_mut()
                .find(|(candidate, _)| candidate.id() == key.id())
            {
                write_ref(slot, value);
            } else {
                entries.push((key, value));
            }
        }
    }

    pub(crate) fn dictionary_delete(&mut self, key: &PropertyKey) -> bool {
        let Some(entries) = self.dictionary.as_mut() else {
            return false;
        };
        let Some(position) = entries
            .iter()
            .position(|(candidate, _)| candidate.id() == key.id())
        else {
            return false;
        };
        entries.remove(position);
        true
    }

    pub(crate) fn dictionary_has(&self, key: &PropertyKey) -> bool {
        self.dictionary.as_deref().is_some_and(|entries| {
            entries
                .iter()
                .any(|(candidate, _)| candidate.id() == key.id())
        })
    }

    /// Converte o objeto para modo dicionário (usado após muitas remoções).
    pub(crate) fn convert_to_dictionary(&mut self, shapes: &ShapeTable) {
        if self.dictionary.is_some() {
            return;
        }
        let keys = shapes.keys(self.shape).unwrap_or_default();
        let mut entries = Vec::with_capacity(self.slot_len());
        for (slot, key) in keys.into_iter().enumerate() {
            if let Some(value) = self.slot_get(slot) {
                entries.push((key, value));
            }
        }
        self.dictionary = Some(entries);
        self.shape = ShapeId::ROOT;
        self.inline = [Value::UNDEFINED; INLINE_SLOTS];
        self.inline_len = 0;
        self.overflow.clear();
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer) {
        if let Some(entries) = &self.dictionary {
            for (_, value) in entries {
                tracer.mark_value(*value);
            }
            return;
        }
        for value in &self.inline[..usize::from(self.inline_len)] {
            tracer.mark_value(*value);
        }
        for value in &self.overflow {
            tracer.mark_value(*value);
        }
    }

    pub(crate) fn update_refs(&mut self, relocator: &Relocator) {
        if let Some(entries) = self.dictionary.as_mut() {
            for (_, value) in entries {
                *value = relocator.resolve_value(*value);
            }
            return;
        }
        for value in &mut self.inline[..usize::from(self.inline_len)] {
            *value = relocator.resolve_value(*value);
        }
        for value in &mut self.overflow {
            *value = relocator.resolve_value(*value);
        }
    }
}

fn object_cell(value: Value) -> Result<CellId, ObjectError> {
    value.as_cell().ok_or(ObjectError::NotObject)
}

fn cell_object_data(cell: &HeapCell) -> Option<&ObjectData> {
    match cell {
        HeapCell::Object(object) => Some(object),
        HeapCell::Function(function) => Some(function.props()),
        _ => None,
    }
}

fn cell_object_data_mut(cell: &mut HeapCell) -> Option<&mut ObjectData> {
    match cell {
        HeapCell::Object(object) => Some(object),
        HeapCell::Function(function) => Some(function.props_mut()),
        _ => None,
    }
}

fn object_data(heap: &JsHeap, value: Value) -> Result<&ObjectData, ObjectError> {
    let cell = object_cell(value)?;
    heap.data(cell)
        .and_then(cell_object_data)
        .ok_or(ObjectError::NotObject)
}

fn object_data_mut(heap: &mut JsHeap, value: Value) -> Result<&mut ObjectData, ObjectError> {
    let cell = object_cell(value)?;
    heap.data_mut(cell)
        .and_then(cell_object_data_mut)
        .ok_or(ObjectError::NotObject)
}

/// Aloca uma função com seus campos diretos (código, ambiente, `this`, home,
/// `new.target` e id nativo).
pub fn alloc_function(heap: &mut JsHeap, data: FunctionData) -> Result<Value, GcError> {
    heap.alloc(HeapCell::Function(data))
}

/// Dados diretos da função, se `value` for uma função.
pub fn function_data(heap: &JsHeap, value: Value) -> Option<&FunctionData> {
    let cell = value.as_cell()?;
    match heap.data(cell)? {
        HeapCell::Function(function) => Some(function),
        _ => None,
    }
}

/// Dados diretos da função para escrita.
pub fn function_data_mut(heap: &mut JsHeap, value: Value) -> Option<&mut FunctionData> {
    let cell = value.as_cell()?;
    match heap.data_mut(cell)? {
        HeapCell::Function(function) => Some(function),
        _ => None,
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
    if data.is_dictionary() {
        return data.dictionary_get(key);
    }
    let slot = shapes.find(data.shape(), key)?;
    data.slot_get(slot)
}

/// Shape atual de um objeto ou dos named properties de um array.
///
/// Retorna `None` para objetos em modo dicionário (sem shape).
pub fn object_shape_id(heap: &JsHeap, object: Value) -> Option<ShapeId> {
    let cell = object.as_cell()?;
    match heap.data(cell)? {
        HeapCell::Object(data) => (!data.is_dictionary()).then(|| data.shape()),
        HeapCell::Function(data) => (!data.props().is_dictionary()).then(|| data.props().shape()),
        HeapCell::Array(data) => {
            let props = data.props();
            (!props.is_dictionary()).then(|| props.shape())
        }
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
    match heap.data(cell)? {
        HeapCell::Object(data)
            if !data.is_dictionary() && data.shape() == expected_shape =>
        {
            data.slot_get(slot)
        }
        HeapCell::Function(data)
            if !data.props().is_dictionary() && data.props().shape() == expected_shape =>
        {
            data.props().slot_get(slot)
        }
        HeapCell::Array(data)
            if !data.props().is_dictionary() && data.props().shape() == expected_shape =>
        {
            data.props().slot_get(slot)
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
    let data = match heap.data_mut(cell) {
        Some(cell_data) => match cell_object_data_mut(cell_data) {
            Some(data) => data,
            None => {
                if let HeapCell::Array(data) = cell_data {
                    data.props_mut()
                } else {
                    return false;
                }
            }
        },
        None => return false,
    };
    if data.is_dictionary() || data.shape() != expected_shape {
        return false;
    }
    data.slot_set(slot, value)
}

/// Retorna `true` se o objeto tem a propriedade própria.
pub fn object_has_own(
    heap: &JsHeap,
    shapes: &ShapeTable,
    object: Value,
    key: &PropertyKey,
) -> bool {
    let Ok(data) = object_data(heap, object) else {
        return false;
    };
    if data.is_dictionary() {
        return data.dictionary_has(key);
    }
    shapes.find(data.shape(), key).is_some()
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
    {
        let data = object_data(heap, object)?;
        if data.is_dictionary() {
            let data = object_data_mut(heap, object)?;
            data.dictionary_set(key, value);
            return Ok(());
        }
    }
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
        let pushed = data.slot_push(Value::UNDEFINED);
        debug_assert_eq!(pushed, slot);
    }
    if !data.slot_set(slot, value) {
        return Err(ObjectError::InvalidShape);
    }
    Ok(())
}

/// Remove uma propriedade própria; retorna `true` se ela existia.
pub fn object_delete(
    heap: &mut JsHeap,
    shapes: &mut ShapeTable,
    object: Value,
    key: &PropertyKey,
) -> Result<bool, ObjectError> {
    let dictionary = object_data(heap, object)?.is_dictionary();
    if dictionary {
        let data = object_data_mut(heap, object)?;
        return Ok(data.dictionary_delete(key));
    }
    let current_shape = object_data(heap, object)?.shape();
    if !shapes.contains(current_shape) {
        return Err(ObjectError::InvalidShape);
    }
    let Some((new_shape, removed_slot)) = shapes.delete_key(current_shape, key) else {
        return Ok(false);
    };
    let data = object_data_mut(heap, object)?;
    data.set_shape(new_shape);
    data.slot_remove(removed_slot);
    let deletes = data.deletes().saturating_add(1);
    data.set_deletes(deletes);
    if deletes >= DICT_DELETE_THRESHOLD {
        data.convert_to_dictionary(shapes);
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
    let keys: Vec<PropertyKey> = if let Some(entries) = data.dictionary_entries() {
        entries.iter().map(|(key, _)| *key).collect()
    } else {
        shapes.keys(data.shape()).ok_or(ObjectError::InvalidShape)?
    };
    let mut indexed: Vec<(u32, PropertyKey)> = Vec::new();
    let mut named: Vec<PropertyKey> = Vec::new();
    for key in keys {
        if let Some(index) = key.array_index() {
            indexed.push((index, key));
        } else {
            named.push(key);
        }
    }
    indexed.sort_by_key(|(index, _)| *index);
    let mut result: Vec<PropertyKey> = indexed.into_iter().map(|(_, key)| key).collect();
    result.extend(named);
    Ok(result)
}
