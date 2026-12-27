use atom_objects::{BuiltinHost, HeapCell, HostError, PropertyDescriptor, PropertyKey};
use atom_value::Value;

use crate::helpers::key;
use crate::std05_collections::{MapData, SetData, payload_ref};
pub(crate) const ITER_ITEMS: &str = "\0iter_items";
const ITER_INDEX: &str = "\0iter_index";

fn collection_items_array(
    host: &mut dyn BuiltinHost,
    items: &[Value],
) -> Result<Value, HostError> {
    let array = host.alloc_array(items.len())?;
    let guard = host.roots().pin(array);
    for (index, &item) in items.iter().enumerate() {
        host.set_property(array, &PropertyKey::from_utf8(&index.to_string()), item)?;
    }
    drop(guard);
    Ok(array)
}

fn make_collection_iterator(
    host: &mut dyn BuiltinHost,
    items: Value,
) -> Result<Value, HostError> {
    let items_guard = host.roots().pin(items);
    let proto = host.intrinsics().object_proto;
    let iter = host.alloc_object(proto)?;
    let iter_guard = host.roots().pin(iter);
    let hidden = |value: Value| PropertyDescriptor {
        value: Some(value),
        writable: Some(true),
        enumerable: Some(false),
        configurable: Some(true),
        ..Default::default()
    };
    host.define_own_property(iter, &key(ITER_ITEMS), hidden(items))?;
    host.define_own_property(iter, &key(ITER_INDEX), hidden(Value::from_i32(0)))?;
    let next = host.register_native("next", 0, false, collection_iter_next)?;
    let next_guard = host.roots().pin(next);
    host.define_own_property(iter, &key("next"), hidden(next))?;
    drop(next_guard);
    let self_iter = host.register_native("Symbol(Symbol.iterator)", 0, false, collection_iter_self)?;
    let self_guard = host.roots().pin(self_iter);
    host.define_own_property(iter, &key("Symbol(Symbol.iterator)"), hidden(self_iter))?;
    drop(self_guard);
    drop(iter_guard);
    drop(items_guard);
    Ok(iter)
}

fn collection_iter_self(
    _host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    Ok(this)
}

fn collection_iter_next(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let items = host.get_property(this, &key(ITER_ITEMS))?;
    let length = host
        .get_property(items, &key("length"))?
        .as_int32()
        .unwrap_or(0)
        .max(0) as usize;
    let index = host
        .get_property(this, &key(ITER_INDEX))?
        .as_int32()
        .unwrap_or(0)
        .max(0) as usize;
    let out = host.alloc_object(host.intrinsics().object_proto)?;
    let out_guard = host.roots().pin(out);
    if index >= length {
        host.set_property(out, &key("value"), Value::UNDEFINED)?;
        host.set_property(out, &key("done"), Value::TRUE)?;
    } else {
        let value = host.get_property(items, &PropertyKey::from_utf8(&index.to_string()))?;
        let value_guard = host.roots().pin(value);
        host.set_property(this, &key(ITER_INDEX), Value::from_i32((index + 1) as i32))?;
        host.set_property(out, &key("value"), value)?;
        host.set_property(out, &key("done"), Value::FALSE)?;
        drop(value_guard);
    }
    drop(out_guard);
    Ok(out)
}

pub(crate) fn map_entries(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = payload_ref::<MapData>(host, this, "Map.prototype.entries requires a Map")?;
    let entries = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<MapData>()
            .expect("MapData")
            .table
            .entries_vec()
    };
    let mut pairs = Vec::with_capacity(entries.len());
    for (k, v) in entries {
        let pair = collection_items_array(host, &[k, v])?;
        pairs.push(pair);
    }
    let items = collection_items_array(host, &pairs)?;
    make_collection_iterator(host, items)
}
pub(crate) fn map_keys(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = payload_ref::<MapData>(host, this, "Map.prototype.keys requires a Map")?;
    let keys = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<MapData>()
            .expect("MapData")
            .table
            .keys_vec()
    };
    let items = collection_items_array(host, &keys)?;
    make_collection_iterator(host, items)
}

pub(crate) fn map_values(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = payload_ref::<MapData>(host, this, "Map.prototype.values requires a Map")?;
    let values = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<MapData>()
            .expect("MapData")
            .table
            .values_vec()
    };
    let items = collection_items_array(host, &values)?;
    make_collection_iterator(host, items)
}

pub(crate) fn set_values(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = payload_ref::<SetData>(host, this, "Set.prototype.values requires a Set")?;
    let values = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<SetData>()
            .expect("SetData")
            .table
            .keys_vec()
    };
    let items = collection_items_array(host, &values)?;
    make_collection_iterator(host, items)
}

pub(crate) fn set_entries(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = payload_ref::<SetData>(host, this, "Set.prototype.entries requires a Set")?;
    let values = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<SetData>()
            .expect("SetData")
            .table
            .keys_vec()
    };
    let mut pairs = Vec::with_capacity(values.len());
    for v in values {
        let pair = collection_items_array(host, &[v, v])?;
        pairs.push(pair);
    }
    let items = collection_items_array(host, &pairs)?;
    make_collection_iterator(host, items)
}
