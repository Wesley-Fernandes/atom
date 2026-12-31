#![allow(dead_code)]
//! Propriedades, protótipos e objetos internos do interpretador (BC-04+).
//!
//! Objetos comuns, arrays e funções compartilham o modelo de propriedades de
//! `atom_objects`; slots internos (protótipo, ambiente, função compilada,
//! acessores) usam chaves ocultas com o prefixo U+0000.

use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_objects::{
    HeapCell, PropertyKey, alloc_array, alloc_object, array_delete, array_delete_named, array_get,
    array_get_named, array_length, array_named_keys, array_set, array_set_length, array_set_named,
    object_delete, object_get, object_own_keys, object_set,
};
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::convert::Hint;
use crate::runtime::Runtime;

/// Classe de célula que o interpretador reconhece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeapKind {
    Object,
    Array,
    String,
}

pub(crate) fn heap_kind(rt: &Runtime, value: Value) -> Option<HeapKind> {
    let cell = value.as_cell()?;
    match rt.heap.get(cell).map(|cell| cell.data()) {
        Some(HeapCell::Object(_)) | Some(HeapCell::Function(_)) | Some(HeapCell::Builtin(_)) => {
            Some(HeapKind::Object)
        }
        Some(HeapCell::Array(_)) => Some(HeapKind::Array),
        Some(HeapCell::String(_)) => Some(HeapKind::String),
        _ => None,
    }
}

fn resolve_backing(rt: &Runtime, value: Value) -> Value {
    if let Some(cell) = value.as_cell()
        && let Some(backing) = rt.builtin_backing(cell)
    {
        return backing;
    }
    value
}

pub(crate) fn is_object_like(rt: &Runtime, value: Value) -> bool {
    matches!(
        heap_kind(rt, value),
        Some(HeapKind::Object | HeapKind::Array)
    )
}

pub(crate) fn hidden_key(name: &str) -> PropertyKey {
    let mut units = Vec::with_capacity(name.len() + 1);
    units.push(0);
    units.extend(name.encode_utf16());
    PropertyKey::from_utf16(&units)
}

pub(crate) fn binding_key(prefix: u8, name: &[u16]) -> PropertyKey {
    let mut units = Vec::with_capacity(name.len() + 3);
    units.push(0);
    units.push(u16::from(prefix));
    units.push(u16::from(b':'));
    units.extend_from_slice(name);
    PropertyKey::from_utf16(&units)
}

pub(crate) fn accessor_key(prefix: u8, key: &[u16]) -> PropertyKey {
    binding_key(prefix, key)
}

pub(crate) fn is_hidden_key(key: &PropertyKey) -> bool {
    key.as_utf16().first() == Some(&0)
}

fn units_eq_ascii(units: &[u16], text: &str) -> bool {
    units.len() == text.len()
        && units
            .iter()
            .zip(text.bytes())
            .all(|(&unit, byte)| unit == u16::from(byte))
}

/// Bit da propriedade preguiçosa de função que corresponde à chave (0 se não for).
pub(crate) fn lazy_bit_for_key(key: &PropertyKey) -> u8 {
    let units = key.as_utf16();
    if units.first() == Some(&0) {
        return 0;
    }
    if units_eq_ascii(units, "name") {
        atom_objects::LAZY_NAME
    } else if units_eq_ascii(units, "length") {
        atom_objects::LAZY_LENGTH
    } else if units_eq_ascii(units, "prototype") {
        atom_objects::LAZY_PROTOTYPE
    } else {
        0
    }
}

/// Bits das propriedades sob demanda ainda pendentes em uma função.
pub(crate) fn function_lazy_mask(rt: &Runtime, value: Value) -> u8 {
    atom_objects::function_data(&rt.heap, value)
        .map(|function| function.lazy_props())
        .unwrap_or(0)
}

/// Cria as propriedades `name`, `length` e `prototype` pendentes de uma função,
/// na ordem original de criação.
pub(crate) fn ensure_function_props(rt: &mut Runtime, value: Value) -> Result<(), RuntimeError> {
    let mask = function_lazy_mask(rt, value);
    if mask == 0 {
        return Ok(());
    }
    let Some(data) = atom_objects::function_data_mut(&mut rt.heap, value) else {
        return Ok(());
    };
    data.set_lazy_props(0);
    let info = function_info(rt, value);
    let guard = rt.roots.pin(value);
    if mask & atom_objects::LAZY_NAME != 0 {
        let name = info.as_ref().map(|info| info.name.as_str()).unwrap_or("");
        let name_value = rt.intern_ascii(name)?;
        let name_guard = rt.roots.pin(name_value);
        define_own_data(rt, value, &PropertyKey::from_utf8("name"), name_value)?;
        drop(name_guard);
    }
    if mask & atom_objects::LAZY_LENGTH != 0 {
        let count = info.as_ref().map(|info| info.param_count).unwrap_or(0);
        define_own_data(
            rt,
            value,
            &PropertyKey::from_utf8("length"),
            Value::from_f64(f64::from(count)),
        )?;
    }
    if mask & atom_objects::LAZY_PROTOTYPE != 0 {
        let proto = alloc_object_value(rt)?;
        let proto_guard = rt.roots.pin(proto);
        define_own_data(rt, value, &PropertyKey::from_utf8("prototype"), proto)?;
        define_own_data(rt, proto, &PropertyKey::from_utf8("constructor"), value)?;
        drop(proto_guard);
    }
    drop(guard);
    Ok(())
}

/// Materializa as propriedades pendentes quando a chave é uma delas.
pub(crate) fn ensure_function_props_for_key(
    rt: &mut Runtime,
    value: Value,
    key: &PropertyKey,
) -> Result<(), RuntimeError> {
    let bit = lazy_bit_for_key(key);
    if bit != 0 && function_lazy_mask(rt, value) & bit != 0 {
        ensure_function_props(rt, value)?;
    }
    Ok(())
}

fn own_named_get(rt: &Runtime, object: Value, key: &PropertyKey) -> Option<Value> {
    if let Some(cell) = object.as_cell()
        && let Some(backing) = rt.builtin_backing(cell)
    {
        return object_get(&rt.heap, &rt.shapes, backing, key);
    }
    match heap_kind(rt, object)? {
        HeapKind::Object => object_get(&rt.heap, &rt.shapes, object, key),
        HeapKind::Array => array_get_named(&rt.heap, &rt.shapes, object, key),
        HeapKind::String => None,
    }
}

pub(crate) fn hidden_get_key(rt: &Runtime, object: Value, key: &PropertyKey) -> Option<Value> {
    own_named_get(rt, object, key)
}

pub(crate) fn hidden_get(rt: &Runtime, object: Value, name: &str) -> Option<Value> {
    let key = hidden_key(name);
    own_named_get(rt, object, &key)
}

pub(crate) fn hidden_set_key(
    rt: &mut Runtime,
    object: Value,
    key: PropertyKey,
    value: Value,
) -> Result<(), RuntimeError> {
    let target = resolve_backing(rt, object);
    match heap_kind(rt, target) {
        Some(HeapKind::Object) => object_set(&mut rt.heap, &mut rt.shapes, target, key, value)?,
        Some(HeapKind::Array) => array_set_named(&mut rt.heap, &mut rt.shapes, target, key, value)?,
        _ => {
            return Err(RuntimeError::TypeError(
                "valor não é um objeto comum".to_string(),
            ));
        }
    }
    Ok(())
}

pub(crate) fn hidden_set(
    rt: &mut Runtime,
    object: Value,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    hidden_set_key(rt, object, hidden_key(name), value)
}

pub(crate) fn hidden_delete(
    rt: &mut Runtime,
    object: Value,
    name: &str,
) -> Result<bool, RuntimeError> {
    let key = hidden_key(name);
    match heap_kind(rt, object) {
        Some(HeapKind::Object) => Ok(object_delete(&mut rt.heap, &mut rt.shapes, object, &key)?),
        Some(HeapKind::Array) => Ok(array_delete_named(
            &mut rt.heap,
            &mut rt.shapes,
            object,
            &key,
        )?),
        _ => Ok(false),
    }
}

pub(crate) fn alloc_object_value(rt: &mut Runtime) -> Result<Value, RuntimeError> {
    let proto = rt.intrinsics.object_proto;
    alloc_object_with_proto(rt, proto)
}

pub(crate) fn alloc_object_with_proto(
    rt: &mut Runtime,
    proto: Value,
) -> Result<Value, RuntimeError> {
    let value = alloc_object(&mut rt.heap)?;
    let guard = rt.roots.pin(proto);
    hidden_set_key(rt, value, rt.hidden_keys.proto.clone(), proto)?;
    drop(guard);
    Ok(value)
}

pub(crate) fn alloc_function_with_proto(
    rt: &mut Runtime,
    proto: Value,
    data: atom_objects::FunctionData,
) -> Result<Value, RuntimeError> {
    let value = atom_objects::alloc_function(&mut rt.heap, data)?;
    let guard = rt.roots.pin(proto);
    hidden_set_key(rt, value, rt.hidden_keys.proto.clone(), proto)?;
    drop(guard);
    Ok(value)
}

pub(crate) fn alloc_array_value(rt: &mut Runtime) -> Result<Value, RuntimeError> {
    let proto = rt.intrinsics.array_proto;
    alloc_array_with_proto(rt, proto)
}

pub(crate) fn alloc_array_with_proto(
    rt: &mut Runtime,
    proto: Value,
) -> Result<Value, RuntimeError> {
    let value = alloc_array(&mut rt.heap)?;
    let guard = rt.roots.pin(proto);
    hidden_set_key(rt, value, rt.hidden_keys.proto.clone(), proto)?;
    drop(guard);
    Ok(value)
}

pub(crate) fn get_proto(rt: &Runtime, object: Value) -> Value {
    hidden_get_key(rt, object, &rt.hidden_keys.proto).unwrap_or(Value::UNDEFINED)
}

pub(crate) fn set_proto(rt: &mut Runtime, object: Value, proto: Value) -> Result<(), RuntimeError> {
    if !is_object_like(rt, object) {
        return Err(RuntimeError::TypeError(
            "protótipo só pode ser definido em objeto".to_string(),
        ));
    }
    hidden_set_key(rt, object, rt.hidden_keys.proto.clone(), proto)
}

pub(crate) fn function_info(rt: &Runtime, value: Value) -> Option<Rc<FunctionInfo>> {
    atom_objects::function_data(&rt.heap, value).and_then(|function| function.code().cloned())
}

pub(crate) fn native_id(rt: &Runtime, value: Value) -> Option<i32> {
    atom_objects::function_data(&rt.heap, value).and_then(|function| function.native_id())
}

pub(crate) fn is_constructable(rt: &Runtime, value: Value) -> bool {
    if let Some(function) = atom_objects::function_data(&rt.heap, value) {
        return function.is_constructable();
    }
    atom_objects::function_data(&rt.heap, value).is_none()
        && hidden_get(rt, value, "ctor") == Some(Value::TRUE)
}

pub(crate) fn host_native_id(rt: &Runtime, value: Value) -> Option<usize> {
    value.as_cell()?;
    own_named_get(rt, value, &rt.hidden_keys.host_native)?
        .as_int32()
        .and_then(|v| usize::try_from(v).ok())
}

pub(crate) fn is_callable(rt: &Runtime, value: Value) -> bool {
    function_info(rt, value).is_some()
        || native_id(rt, value).is_some()
        || host_native_id(rt, value).is_some()
}

pub(crate) fn is_array(rt: &Runtime, value: Value) -> bool {
    heap_kind(rt, value) == Some(HeapKind::Array)
}

/// Resultado de uma busca de propriedade na cadeia de protótipos.
pub(crate) enum PropertyLookup {
    Data(Value),
    Getter(Value),
    Missing,
}

fn is_length_key(key: &PropertyKey) -> bool {
    key.as_utf16() == "length".encode_utf16().collect::<Vec<u16>>().as_slice()
}

fn lookup_object_property(rt: &Runtime, object: Value, key: &PropertyKey) -> PropertyLookup {
    let mut current = object;
    for _ in 0..64 {
        let Some(kind) = heap_kind(rt, current) else {
            return PropertyLookup::Missing;
        };
        if kind == HeapKind::Object || kind == HeapKind::Array {
            if let Some(getter) = own_named_get(rt, current, &accessor_key(b'g', key.as_utf16()))
                && is_callable(rt, getter)
            {
                return PropertyLookup::Getter(getter);
            }
        }
        if kind == HeapKind::Array {
            if let Some(index) = key.array_index() {
                if let Some(value) = array_get(&rt.heap, current, index) {
                    return PropertyLookup::Data(value);
                }
            } else if is_length_key(key) {
                let length = array_length(&rt.heap, current).unwrap_or(0);
                return PropertyLookup::Data(Value::from_f64(f64::from(length)));
            } else if let Some(value) = own_named_get(rt, current, key) {
                return PropertyLookup::Data(value);
            }
        } else if kind == HeapKind::Object {
            if let Some(value) = own_named_get(rt, current, key) {
                return PropertyLookup::Data(value);
            }
        }
        let proto = get_proto(rt, current);
        if !is_object_like(rt, proto) {
            return PropertyLookup::Missing;
        }
        current = proto;
    }
    PropertyLookup::Missing
}

fn string_index(length: usize, key: &PropertyKey) -> Option<usize> {
    let index = key.array_index()? as usize;
    (index < length).then_some(index)
}

/// Leitura indexada direta em payload exótico (`TypedArray`).
///
/// Devolve `Ok(None)` quando o valor não é um builtin com índices, para que o
/// caminho comum de propriedades continue.
pub(crate) fn builtin_indexed_get(
    rt: &Runtime,
    object: Value,
    index: u32,
) -> Result<Option<Value>, RuntimeError> {
    let Some(cell) = object.as_cell() else {
        return Ok(None);
    };
    let Some(cell_ref) = rt.heap.get(cell) else {
        return Ok(None);
    };
    let HeapCell::Builtin(payload) = cell_ref.data() else {
        return Ok(None);
    };
    if !payload.supports_indexed() {
        return Ok(None);
    }
    match payload.indexed_get(&rt.heap, index) {
        Some(Ok(value)) => Ok(Some(value)),
        Some(Err(error)) => Err(crate::host_impl::host_error_to_runtime(error)),
        None => Ok(None),
    }
}

/// Escrita indexada direta em payload exótico (`TypedArray`).
///
/// `Ok(false)` significa que o valor não trata índices e o caminho comum deve
/// continuar.
pub(crate) fn builtin_indexed_set(
    rt: &mut Runtime,
    object: Value,
    index: u32,
    value: Value,
) -> Result<bool, RuntimeError> {
    let Some(cell) = object.as_cell() else {
        return Ok(false);
    };
    let supported = {
        let Some(cell_ref) = rt.heap.get(cell) else {
            return Ok(false);
        };
        match cell_ref.data() {
            HeapCell::Builtin(payload) => payload.supports_indexed(),
            _ => false,
        }
    };
    if !supported {
        return Ok(false);
    }
    let number = match value.as_f64() {
        Ok(number) => number,
        Err(_) => rt.coerce_number(value)?,
    };
    let plan = {
        let Some(cell_ref) = rt.heap.get(cell) else {
            return Ok(false);
        };
        let HeapCell::Builtin(payload) = cell_ref.data() else {
            return Ok(false);
        };
        match payload.indexed_write(index, number) {
            Some(Ok(plan)) => plan,
            Some(Err(error)) => return Err(crate::host_impl::host_error_to_runtime(error)),
            None => return Ok(false),
        }
    };
    if plan.len == 0 {
        return Ok(true);
    }
    let Some(buffer_ref) = rt.heap.get_mut(plan.buffer) else {
        return Ok(true);
    };
    let HeapCell::Builtin(buffer) = buffer_ref.data_mut() else {
        return Ok(true);
    };
    buffer
        .write_bytes_at(plan.offset, &plan.bytes[..usize::from(plan.len)])
        .map_err(crate::host_impl::host_error_to_runtime)?;
    Ok(true)
}

/// Busca uma propriedade em um valor qualquer (inclusive primitivos).
pub(crate) fn get_property(rt: &mut Runtime, object: Value, key: &PropertyKey) -> PropertyLookup {
    if let Some(index) = key.array_index()
        && let Ok(Some(value)) = builtin_indexed_get(rt, object, index)
    {
        return PropertyLookup::Data(value);
    }
    if is_object_like(rt, object) {
        let _ = ensure_function_props_for_key(rt, object, key);
        return lookup_object_property(rt, object, key);
    }
    if object.is_number() {
        let proto = rt.intrinsics.number_proto;
        return lookup_object_property(rt, proto, key);
    }
    if object.is_boolean() {
        let proto = rt.intrinsics.boolean_proto;
        return lookup_object_property(rt, proto, key);
    }
    if rt.is_string(object) {
        let length = rt.string_len(object).unwrap_or(0);
        if is_length_key(key) {
            return PropertyLookup::Data(Value::from_f64(length as f64));
        }
        if let Some(index) = string_index(length, key)
            && let Some(unit) = rt.string_unit_at(object, index)
            && let Ok(value) = rt.alloc_units(&[unit])
        {
            return PropertyLookup::Data(value);
        }
        let proto = rt.intrinsics.string_proto;
        return lookup_object_property(rt, proto, key);
    }
    if crate::bigint::is_bigint(rt, object) {
        let proto = rt.host_intrinsics.bigint_proto;
        if !proto.is_undefined() {
            return lookup_object_property(rt, proto, key);
        }
    }
    PropertyLookup::Missing
}

/// Resultado de `[[Set]]`: escrita direta ou chamada de um setter.
pub(crate) enum SetOutcome {
    Done,
    Setter(Value),
}

fn find_setter(rt: &Runtime, object: Value, key: &PropertyKey) -> Option<Value> {
    let mut current = object;
    for _ in 0..64 {
        if !is_object_like(rt, current) {
            return None;
        }
        if let Some(setter) = own_named_get(rt, current, &accessor_key(b's', key.as_utf16()))
            && is_callable(rt, setter)
        {
            return Some(setter);
        }
        current = get_proto(rt, current);
    }
    None
}

fn clear_accessors(rt: &mut Runtime, object: Value, key: &PropertyKey) -> Result<(), RuntimeError> {
    let target = resolve_backing(rt, object);
    if let Some(cell) = target.as_cell()
        && matches!(
            rt.heap.get(cell).map(|c| c.data()),
            Some(HeapCell::Builtin(_))
        )
    {
        return Ok(());
    }
    for prefix in *b"gs" {
        let hidden = accessor_key(prefix, key.as_utf16());
        match heap_kind(rt, target) {
            Some(HeapKind::Object) => {
                object_delete(&mut rt.heap, &mut rt.shapes, target, &hidden)?;
            }
            Some(HeapKind::Array) => {
                array_delete_named(&mut rt.heap, &mut rt.shapes, target, &hidden)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Define ou sobrescreve uma propriedade própria de dados.
pub(crate) fn define_own_data(
    rt: &mut Runtime,
    object: Value,
    key: &PropertyKey,
    value: Value,
) -> Result<(), RuntimeError> {
    let target = resolve_backing(rt, object);
    if !is_hidden_key(key) && function_lazy_mask(rt, target) != 0 {
        ensure_function_props(rt, target)?;
    }
    if target == rt.global_object {
        let has_data = own_named_get(rt, target, key).is_some();
        let units = key.as_utf16();
        let has_accessor = own_named_get(rt, target, &accessor_key(b'g', units)).is_some()
            || own_named_get(rt, target, &accessor_key(b's', units)).is_some();
        if !has_data || has_accessor {
            rt.bump_global_version();
        }
    }
    clear_accessors(rt, object, key)?;
    match heap_kind(rt, target) {
        Some(HeapKind::Object) => {
            object_set(&mut rt.heap, &mut rt.shapes, target, key.clone(), value)?;
        }
        Some(HeapKind::Array) => {
            if let Some(index) = key.array_index() {
                array_set(&mut rt.heap, target, index, value)?;
            } else if is_length_key(key) {
                let number = rt.coerce_number(value)?;
                if number < 0.0 || number > f64::from(u32::MAX) || number.fract() != 0.0 {
                    return Err(RuntimeError::TypeError(
                        "comprimento de array inválido".to_string(),
                    ));
                }
                array_set_length(&mut rt.heap, target, number as u32)?;
            } else {
                array_set_named(&mut rt.heap, &mut rt.shapes, target, key.clone(), value)?;
            }
        }
        _ => {
            return Err(RuntimeError::TypeError(
                "não é possível definir propriedade em não objeto".to_string(),
            ));
        }
    }
    Ok(())
}

/// Executa `[[Set]]` em um valor, devolvendo o setter quando houver acessor.
pub(crate) fn set_property(
    rt: &mut Runtime,
    object: Value,
    key: &PropertyKey,
    value: Value,
    strict: bool,
) -> Result<SetOutcome, RuntimeError> {
    if !is_object_like(rt, object) {
        if strict || object.is_undefined() || object.is_null() {
            return Err(RuntimeError::TypeError(
                "não é possível atribuir propriedade".to_string(),
            ));
        }
        return Ok(SetOutcome::Done);
    }
    if !is_hidden_key(key) && function_lazy_mask(rt, object) != 0 {
        ensure_function_props(rt, object)?;
    }
    if let Some(index) = key.array_index()
        && builtin_indexed_set(rt, object, index, value)?
    {
        return Ok(SetOutcome::Done);
    }
    if let Some(setter) = own_setter(rt, object, key) {
        return Ok(SetOutcome::Setter(setter));
    }
    if own_getter(rt, object, key).is_some() {
        if strict {
            return Err(RuntimeError::TypeError(
                "propriedade somente leitura".to_string(),
            ));
        }
        return Ok(SetOutcome::Done);
    }
    if own_named_get(rt, object, key).is_some() {
        define_own_data(rt, object, key, value)?;
        return Ok(SetOutcome::Done);
    }
    if let Some(setter) = find_setter(rt, get_proto(rt, object), key) {
        return Ok(SetOutcome::Setter(setter));
    }
    define_own_data(rt, object, key, value)?;
    Ok(SetOutcome::Done)
}

pub(crate) fn delete_property(
    rt: &mut Runtime,
    object: Value,
    key: &PropertyKey,
) -> Result<bool, RuntimeError> {
    let bit = lazy_bit_for_key(key);
    if bit != 0 && function_lazy_mask(rt, object) & bit != 0 {
        if let Some(data) = atom_objects::function_data_mut(&mut rt.heap, object) {
            data.clear_lazy_props(bit);
        }
        return Ok(true);
    }
    if object == rt.global_object || resolve_backing(rt, object) == rt.global_object {
        rt.bump_global_version();
    }
    match heap_kind(rt, object) {
        Some(HeapKind::Object) => {
            clear_accessors(rt, object, key)?;
            Ok(object_delete(&mut rt.heap, &mut rt.shapes, object, key)?)
        }
        Some(HeapKind::Array) => {
            if let Some(index) = key.array_index() {
                let deleted = array_delete(&mut rt.heap, object, index)?;
                return Ok(deleted || array_get(&rt.heap, object, index).is_none());
            }
            if is_length_key(key) {
                return Ok(false);
            }
            clear_accessors(rt, object, key)?;
            Ok(array_delete_named(
                &mut rt.heap,
                &mut rt.shapes,
                object,
                key,
            )?)
        }
        _ => Ok(true),
    }
}

pub(crate) fn has_own_property(rt: &Runtime, object: Value, key: &PropertyKey) -> bool {
    match heap_kind(rt, object) {
        Some(HeapKind::Object) => {
            let bit = lazy_bit_for_key(key);
            let lazy = bit != 0 && function_lazy_mask(rt, object) & bit != 0;
            lazy || own_named_get(rt, object, key).is_some()
                || own_named_get(rt, object, &accessor_key(b'g', key.as_utf16())).is_some()
        }
        Some(HeapKind::Array) => {
            if let Some(index) = key.array_index() {
                array_get(&rt.heap, object, index).is_some()
            } else if is_length_key(key) {
                true
            } else {
                own_named_get(rt, object, key).is_some()
                    || own_named_get(rt, object, &accessor_key(b'g', key.as_utf16())).is_some()
            }
        }
        Some(HeapKind::String) => {
            let length = rt.string_len(object).unwrap_or(0);
            is_length_key(key) || string_index(length, key).is_some()
        }
        None => false,
    }
}

pub(crate) fn has_property(rt: &Runtime, object: Value, key: &PropertyKey) -> bool {
    let mut current = object;
    for _ in 0..64 {
        if !is_object_like(rt, current) {
            if matches!(heap_kind(rt, current), Some(HeapKind::String)) {
                return has_own_property(rt, current, key)
                    || has_property(rt, rt.intrinsics.string_proto, key);
            }
            if current.is_number() {
                return has_property(rt, rt.intrinsics.number_proto, key);
            }
            if current.is_boolean() {
                return has_property(rt, rt.intrinsics.boolean_proto, key);
            }
            if crate::bigint::is_bigint(rt, current) {
                let proto = rt.host_intrinsics.bigint_proto;
                return !proto.is_undefined() && has_property(rt, proto, key);
            }
            return false;
        }
        if has_own_property(rt, current, key) {
            return true;
        }
        current = get_proto(rt, current);
    }
    false
}

/// Chaves próprias visíveis (exclui chaves ocultas e buracos de array).
pub(crate) fn own_keys(rt: &mut Runtime, object: Value) -> Result<Vec<PropertyKey>, RuntimeError> {
    match heap_kind(rt, object) {
        Some(HeapKind::Object) => {
            if function_lazy_mask(rt, object) != 0 {
                ensure_function_props(rt, object)?;
            }
            let keys = object_own_keys(&rt.heap, &rt.shapes, object)?;
            Ok(keys.into_iter().filter(|key| !is_hidden_key(key)).collect())
        }
        Some(HeapKind::Array) => {
            let mut keys = Vec::new();
            let length = array_length(&rt.heap, object).unwrap_or(0);
            for index in 0..length {
                if array_get(&rt.heap, object, index).is_some() {
                    let units: Vec<u16> = index.to_string().encode_utf16().collect();
                    keys.push(PropertyKey::from_utf16(&units));
                }
            }
            for key in array_named_keys(&rt.heap, &rt.shapes, object)? {
                if !is_hidden_key(&key) {
                    keys.push(key);
                }
            }
            Ok(keys)
        }
        Some(HeapKind::String) => {
            let len = rt.string_len(object).unwrap_or(0);
            let mut keys = Vec::with_capacity(len + 1);
            for index in 0..len {
                let units: Vec<u16> = index.to_string().encode_utf16().collect();
                keys.push(PropertyKey::from_utf16(&units));
            }
            keys.push(PropertyKey::from_utf8("length"));
            Ok(keys)
        }
        None => Ok(Vec::new()),
    }
}

/// Converte `Value` em chave de propriedade via `ToPropertyKey`.
pub(crate) fn to_property_key(rt: &mut Runtime, value: Value) -> Result<PropertyKey, RuntimeError> {
    let key_value = rt.coerce_property_key(value)?;
    let units = rt.units(key_value)?;
    Ok(PropertyKey::from_utf16(&units))
}

/// Materializa uma chave UTF-16 como string JS (para `for-in` e `Object.keys`).
pub(crate) fn key_to_string(rt: &mut Runtime, key: &PropertyKey) -> Result<Value, RuntimeError> {
    rt.intern_units(key.as_utf16())
}

/// Ajuda a criar `PropertyKey` a partir de um texto ASCII/UTF-8 interno.
pub(crate) fn key_from_str(text: &str) -> PropertyKey {
    PropertyKey::from_utf8(text)
}

/// Converte um valor em número para usos internos (ex.: `ArraySetLength`).
pub(crate) fn to_number_for_length(rt: &mut Runtime, value: Value) -> Result<u32, RuntimeError> {
    let number = rt.coerce_number(value)?;
    if !number.is_finite() || number < 0.0 || number.fract() != 0.0 || number > f64::from(u32::MAX)
    {
        return Err(RuntimeError::TypeError(
            "comprimento de array inválido".to_string(),
        ));
    }
    Ok(number as u32)
}

/// Cria um objeto iterador interno com slots ocultos.
pub(crate) fn alloc_internal_object(
    rt: &mut Runtime,
    proto: Value,
) -> Result<(Value, CellId), RuntimeError> {
    let value = alloc_object_with_proto(rt, proto)?;
    let cell = value
        .as_cell()
        .ok_or_else(|| RuntimeError::TypeError("objeto interno inválido".to_string()))?;
    Ok((value, cell))
}

/// Lê o protótipo para uso em `ToPrimitive` (mantém compatibilidade de API).
pub(crate) fn to_primitive_hint(
    rt: &mut Runtime,
    value: Value,
    hint: Hint,
) -> Result<Value, RuntimeError> {
    rt.coerce_primitive(value, hint)
}

/// Retorna `true` se o objeto tem chave própria oculta (uso interno).
pub(crate) fn has_hidden(rt: &Runtime, object: Value, name: &str) -> bool {
    hidden_get(rt, object, name).is_some()
}

/// Define (ou substitui) um acessor `get`/`set` em uma propriedade.
pub(crate) fn define_accessor(
    rt: &mut Runtime,
    object: Value,
    key: &PropertyKey,
    getter: Option<Value>,
    setter: Option<Value>,
) -> Result<(), RuntimeError> {
    if !is_object_like(rt, object) {
        return Err(RuntimeError::TypeError("acessor exige objeto".to_string()));
    }
    if !is_hidden_key(key) && function_lazy_mask(rt, object) != 0 {
        ensure_function_props(rt, object)?;
    }
    if object == rt.global_object || resolve_backing(rt, object) == rt.global_object {
        rt.bump_global_version();
    }
    let data_missing = match heap_kind(rt, object) {
        Some(HeapKind::Object) => object_get(&rt.heap, &rt.shapes, object, key).is_none(),
        Some(HeapKind::Array) => {
            if let Some(index) = key.array_index() {
                array_get(&rt.heap, object, index).is_none()
            } else {
                array_get_named(&rt.heap, &rt.shapes, object, key).is_none()
            }
        }
        _ => false,
    };
    if data_missing && key.array_index().is_none() {
        match heap_kind(rt, object) {
            Some(HeapKind::Object) => {
                object_set(
                    &mut rt.heap,
                    &mut rt.shapes,
                    object,
                    key.clone(),
                    Value::UNDEFINED,
                )?;
            }
            Some(HeapKind::Array) => {
                array_set_named(
                    &mut rt.heap,
                    &mut rt.shapes,
                    object,
                    key.clone(),
                    Value::UNDEFINED,
                )?;
            }
            _ => {}
        }
    }
    let getter_key = accessor_key(b'g', key.as_utf16());
    let setter_key = accessor_key(b's', key.as_utf16());
    if let Some(value) = getter {
        hidden_set_key(rt, object, getter_key, value)?;
    }
    if let Some(value) = setter {
        hidden_set_key(rt, object, setter_key, value)?;
    }
    Ok(())
}

/// Lê o acesso `get` de uma propriedade própria.
pub(crate) fn own_getter(rt: &Runtime, object: Value, key: &PropertyKey) -> Option<Value> {
    let getter = own_named_get(rt, object, &accessor_key(b'g', key.as_utf16()))?;
    is_callable(rt, getter).then_some(getter)
}

/// Lê o acesso `set` de uma propriedade própria.
pub(crate) fn own_setter(rt: &Runtime, object: Value, key: &PropertyKey) -> Option<Value> {
    let setter = own_named_get(rt, object, &accessor_key(b's', key.as_utf16()))?;
    is_callable(rt, setter).then_some(setter)
}

/// Retorna as chaves próprias brutas de um objeto (inclui chaves ocultas).
pub(crate) fn raw_own_keys(rt: &Runtime, object: Value) -> Result<Vec<PropertyKey>, RuntimeError> {
    match heap_kind(rt, object) {
        Some(HeapKind::Object) => Ok(object_own_keys(&rt.heap, &rt.shapes, object)?),
        Some(HeapKind::Array) => {
            array_named_keys(&rt.heap, &rt.shapes, object).map_err(RuntimeError::from)
        }
        _ => Ok(Vec::new()),
    }
}

/// Indica se o valor é um objeto ou array com célula válida.
pub(crate) fn cell_id_of(value: Value) -> Option<CellId> {
    value.as_cell()
}
