use std::any::Any;
use std::collections::HashMap;

use atom_gc::Tracer;
use atom_objects::{BuiltinHost, BuiltinPayload, HostError, PropertyDescriptor, PropertyKey};
use atom_value::{CellId, Value};

use crate::helpers::{
    is_string_value, is_symbol, key, require_object_coercible, same_value, set_ctor_prop,
    set_data_prop, set_fn,
};

#[derive(Debug, Default)]
pub struct ObjectFlagsPayload {
    pub extensible: bool,
    pub sealed: bool,
    pub frozen: bool,
}

impl BuiltinPayload for ObjectFlagsPayload {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Instala `Object` e `Object.prototype`.
pub fn install_object(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let obj_proto = host.intrinsics().object_proto;

    set_fn(host, obj_proto, "toString", 0, object_proto_to_string)?;
    set_fn(
        host,
        obj_proto,
        "toLocaleString",
        0,
        object_proto_to_locale_string,
    )?;
    set_fn(host, obj_proto, "valueOf", 0, object_proto_value_of)?;
    set_fn(
        host,
        obj_proto,
        "hasOwnProperty",
        1,
        object_proto_has_own_property,
    )?;
    set_fn(
        host,
        obj_proto,
        "isPrototypeOf",
        1,
        object_proto_is_prototype_of,
    )?;
    set_fn(
        host,
        obj_proto,
        "propertyIsEnumerable",
        1,
        object_proto_prop_is_enum,
    )?;
    crate::std01_object_annexb::install_object_annexb(host, obj_proto)?;

    let ctor = set_ctor_prop(host, global, "Object", 1, object_ctor, obj_proto)?;
    let guard = host.roots().pin(ctor);
    set_fn(host, ctor, "create", 2, object_create)?;
    set_fn(host, ctor, "keys", 1, object_keys)?;
    set_fn(host, ctor, "values", 1, object_values)?;
    set_fn(host, ctor, "entries", 1, object_entries)?;
    set_fn(host, ctor, "fromEntries", 1, object_from_entries)?;
    set_fn(host, ctor, "assign", 2, object_assign)?;
    set_fn(host, ctor, "hasOwn", 2, object_has_own)?;
    set_fn(
        host,
        ctor,
        "getOwnPropertyNames",
        1,
        object_get_own_property_names,
    )?;
    set_fn(
        host,
        ctor,
        "getOwnPropertySymbols",
        1,
        object_get_own_property_symbols,
    )?;
    set_fn(
        host,
        ctor,
        "getOwnPropertyDescriptor",
        2,
        object_get_own_property_descriptor,
    )?;
    set_fn(
        host,
        ctor,
        "getOwnPropertyDescriptors",
        1,
        object_get_own_property_descriptors,
    )?;
    set_fn(host, ctor, "defineProperty", 3, object_define_property)?;
    set_fn(host, ctor, "defineProperties", 2, object_define_properties)?;
    set_fn(host, ctor, "getPrototypeOf", 1, object_get_prototype_of)?;
    set_fn(host, ctor, "setPrototypeOf", 2, object_set_prototype_of)?;
    set_fn(host, ctor, "is", 2, object_is)?;
    set_fn(host, ctor, "freeze", 1, object_freeze)?;
    set_fn(host, ctor, "seal", 1, object_seal)?;
    set_fn(
        host,
        ctor,
        "preventExtensions",
        1,
        object_prevent_extensions,
    )?;
    set_fn(host, ctor, "isFrozen", 1, object_is_frozen)?;
    set_fn(host, ctor, "isSealed", 1, object_is_sealed)?;
    set_fn(host, ctor, "isExtensible", 1, object_is_extensible)?;
    set_fn(host, ctor, "groupBy", 2, object_group_by)?;
    drop(guard);
    Ok(())
}

fn to_object(host: &mut dyn BuiltinHost, val: Value) -> Result<Value, HostError> {
    require_object_coercible(val)?;
    if host.is_object(val) || host.is_callable(val) {
        return Ok(val);
    }
    let obj = host.alloc_object(host.intrinsics().object_proto)?;
    let guard = host.roots().pin(obj);
    set_data_prop(host, obj, "__primitive__", val, false, false, false)?;
    drop(guard);
    Ok(obj)
}

fn object_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    if val.is_undefined() || val.is_null() {
        return host.alloc_object(host.intrinsics().object_proto);
    }
    to_object(host, val)
}

fn object_create(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let proto = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !proto.is_null() && !host.is_object(proto) && !host.is_callable(proto) {
        return Err(HostError::TypeError(
            "Object prototype may only be an Object or null".to_string(),
        ));
    }
    let obj = host.alloc_object(proto)?;
    let guard = host.roots().pin(obj);
    if let Some(props) = args.get(1).copied() {
        if !props.is_undefined() {
            apply_define_properties(host, obj, props)?;
        }
    }
    drop(guard);
    Ok(obj)
}

fn is_hidden_or_symbol(k: &PropertyKey) -> bool {
    k.as_utf16().first() == Some(&0)
}

fn is_symbol_key(k: &PropertyKey) -> bool {
    // Chaves de símbolo usam prefixo `\0sym:`
    let u = k.as_utf16();
    u.len() >= 5
        && u[0] == 0
        && u[1] == b's' as u16
        && u[2] == b'y' as u16
        && u[3] == b'm' as u16
        && u[4] == b':' as u16
}

fn own_string_keys(
    host: &mut dyn BuiltinHost,
    obj: Value,
    only_enum: bool,
) -> Result<Vec<PropertyKey>, HostError> {
    let keys = host.own_keys(obj)?;
    let mut out = Vec::new();
    for k in keys {
        if is_hidden_or_symbol(&k) {
            continue;
        }
        if only_enum {
            if let Some(desc) = host.get_own_property_descriptor(obj, &k) {
                if desc.enumerable == Some(false) {
                    continue;
                }
            }
        }
        out.push(k);
    }
    Ok(out)
}

fn object_keys(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let keys = own_string_keys(host, obj, true)?;
    let arr = host.alloc_array(keys.len())?;
    let arr_guard = host.roots().pin(arr);
    for (i, k) in keys.iter().enumerate() {
        let s = host.intern_utf16(k.as_utf16())?;
        let sg = host.roots().pin(s);
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), s)?;
        drop(sg);
    }
    drop(arr_guard);
    drop(guard);
    Ok(arr)
}

fn object_values(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let keys = own_string_keys(host, obj, true)?;
    let arr = host.alloc_array(keys.len())?;
    let arr_guard = host.roots().pin(arr);
    for (i, k) in keys.iter().enumerate() {
        let v = host.get_property(obj, k)?;
        let vg = host.roots().pin(v);
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), v)?;
        drop(vg);
    }
    drop(arr_guard);
    drop(guard);
    Ok(arr)
}

fn object_entries(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let keys = own_string_keys(host, obj, true)?;
    let arr = host.alloc_array(keys.len())?;
    let arr_guard = host.roots().pin(arr);
    for (i, k) in keys.iter().enumerate() {
        let pair = host.alloc_array(2)?;
        let pg = host.roots().pin(pair);
        let ks = host.intern_utf16(k.as_utf16())?;
        let ksg = host.roots().pin(ks);
        host.set_property(pair, &key("0"), ks)?;
        drop(ksg);
        let v = host.get_property(obj, k)?;
        let vg = host.roots().pin(v);
        host.set_property(pair, &key("1"), v)?;
        drop(vg);
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), pair)?;
        drop(pg);
    }
    drop(arr_guard);
    drop(guard);
    Ok(arr)
}

fn object_from_entries(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let iterable = args.first().copied().unwrap_or(Value::UNDEFINED);
    require_object_coercible(iterable)?;
    let obj = host.alloc_object(host.intrinsics().object_proto)?;
    let guard = host.roots().pin(obj);
    let iterator_method = host.get_property(iterable, &key("Symbol(Symbol.iterator)"))?;
    if !host.is_callable(iterator_method) {
        return Err(HostError::TypeError(
            "Object.fromEntries requires an iterable".to_string(),
        ));
    }
    let iterator_method_guard = host.roots().pin(iterator_method);
    let iterator = host.call(iterator_method, iterable, &[])?;
    let iterator_guard = host.roots().pin(iterator);
    loop {
        if !host.is_object(iterator) && !host.is_callable(iterator) {
            return Err(HostError::TypeError(
                "Iterator is not an object".to_string(),
            ));
        }
        let next_method = host.get_property(iterator, &key("next"))?;
        if !host.is_callable(next_method) {
            return Err(HostError::TypeError(
                "Iterator next is not a function".to_string(),
            ));
        }
        let next_method_guard = host.roots().pin(next_method);
        let step = host.call(next_method, iterator, &[])?;
        let step_guard = host.roots().pin(step);
        if !host.is_object(step) && !host.is_callable(step) {
            return Err(HostError::TypeError(
                "Iterator result is not an object".to_string(),
            ));
        }
        let done = host.get_property(step, &key("done"))?;
        if host.to_boolean(done) {
            drop(step_guard);
            drop(next_method_guard);
            break;
        }
        let entry = host.get_property(step, &key("value"))?;
        if !host.is_object(entry) && !host.is_callable(entry) {
            return Err(HostError::TypeError(
                "Iterator value is not an entry object".to_string(),
            ));
        }
        let eg = host.roots().pin(entry);
        let k = host.get_property(entry, &key("0"))?;
        let kg = host.roots().pin(k);
        let v = host.get_property(entry, &key("1"))?;
        let vg = host.roots().pin(v);
        let pk = host.to_property_key(k)?;
        host.define_own_property(
            obj,
            &pk,
            PropertyDescriptor {
                value: Some(v),
                writable: Some(true),
                enumerable: Some(true),
                configurable: Some(true),
                ..Default::default()
            },
        )?;
        drop(vg);
        drop(kg);
        drop(eg);
        drop(step_guard);
        drop(next_method_guard);
    }
    drop(iterator_guard);
    drop(iterator_method_guard);
    drop(guard);
    Ok(obj)
}

fn object_assign(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(target);
    for &src in args.iter().skip(1) {
        if src.is_undefined() || src.is_null() {
            continue;
        }
        let from = to_object(host, src)?;
        let fg = host.roots().pin(from);
        let keys = own_string_keys(host, from, true)?;
        for k in keys {
            let val = host.get_property(from, &k)?;
            let vg = host.roots().pin(val);
            host.set_property(target, &k, val)?;
            drop(vg);
        }
        drop(fg);
    }
    drop(guard);
    Ok(target)
}

fn object_has_own(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let has = host.has_own_property(obj, &pk);
    drop(guard);
    Ok(Value::from_bool(has))
}

fn object_get_own_property_names(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let keys = own_string_keys(host, obj, false)?;
    let arr = host.alloc_array(keys.len())?;
    let arr_guard = host.roots().pin(arr);
    for (i, k) in keys.iter().enumerate() {
        let s = host.intern_utf16(k.as_utf16())?;
        let sg = host.roots().pin(s);
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), s)?;
        drop(sg);
    }
    drop(arr_guard);
    drop(guard);
    Ok(arr)
}

fn object_get_own_property_symbols(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let keys = host.own_keys(obj)?;
    let mut syms = Vec::new();
    for k in keys {
        if is_symbol_key(&k) {
            syms.push(k);
        }
    }
    let arr = host.alloc_array(syms.len())?;
    drop(guard);
    Ok(arr)
}

fn descriptor_to_object(
    host: &mut dyn BuiltinHost,
    desc: PropertyDescriptor,
) -> Result<Value, HostError> {
    let obj = host.alloc_object(host.intrinsics().object_proto)?;
    let guard = host.roots().pin(obj);
    if let Some(v) = desc.value {
        set_data_prop(host, obj, "value", v, true, true, true)?;
    }
    if let Some(w) = desc.writable {
        set_data_prop(host, obj, "writable", Value::from_bool(w), true, true, true)?;
    }
    if let Some(g) = desc.get {
        set_data_prop(host, obj, "get", g, true, true, true)?;
    }
    if let Some(s) = desc.set {
        set_data_prop(host, obj, "set", s, true, true, true)?;
    }
    set_data_prop(
        host,
        obj,
        "enumerable",
        Value::from_bool(desc.enumerable.unwrap_or(true)),
        true,
        true,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "configurable",
        Value::from_bool(desc.configurable.unwrap_or(true)),
        true,
        true,
        true,
    )?;
    drop(guard);
    Ok(obj)
}

fn object_to_descriptor(
    host: &mut dyn BuiltinHost,
    obj: Value,
) -> Result<PropertyDescriptor, HostError> {
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Err(HostError::TypeError(
            "Property description must be an object".to_string(),
        ));
    }
    let guard = host.roots().pin(obj);
    let mut desc = PropertyDescriptor::default();
    if host.has_property(obj, &key("enumerable"))? {
        let v = host.get_property(obj, &key("enumerable"))?;
        desc.enumerable = Some(host.to_boolean(v));
    }
    if host.has_property(obj, &key("configurable"))? {
        let v = host.get_property(obj, &key("configurable"))?;
        desc.configurable = Some(host.to_boolean(v));
    }
    if host.has_property(obj, &key("value"))? {
        desc.value = Some(host.get_property(obj, &key("value"))?);
    }
    if host.has_property(obj, &key("writable"))? {
        let v = host.get_property(obj, &key("writable"))?;
        desc.writable = Some(host.to_boolean(v));
    }
    if host.has_property(obj, &key("get"))? {
        let g = host.get_property(obj, &key("get"))?;
        if !g.is_undefined() && !host.is_callable(g) {
            return Err(HostError::TypeError(
                "Getter must be a function".to_string(),
            ));
        }
        desc.get = Some(g);
    }
    if host.has_property(obj, &key("set"))? {
        let s = host.get_property(obj, &key("set"))?;
        if !s.is_undefined() && !host.is_callable(s) {
            return Err(HostError::TypeError(
                "Setter must be a function".to_string(),
            ));
        }
        desc.set = Some(s);
    }
    if (desc.get.is_some() || desc.set.is_some())
        && (desc.value.is_some() || desc.writable.is_some())
    {
        return Err(HostError::TypeError(
            "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute".to_string(),
        ));
    }
    drop(guard);
    Ok(desc)
}

fn object_get_own_property_descriptor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let res = match host.get_own_property_descriptor(obj, &pk) {
        Some(desc) => descriptor_to_object(host, desc)?,
        None => Value::UNDEFINED,
    };
    drop(guard);
    Ok(res)
}

fn object_get_own_property_descriptors(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let guard = host.roots().pin(obj);
    let keys = own_string_keys(host, obj, false)?;
    let out = host.alloc_object(host.intrinsics().object_proto)?;
    let og = host.roots().pin(out);
    for k in keys {
        if let Some(desc) = host.get_own_property_descriptor(obj, &k) {
            let desc_obj = descriptor_to_object(host, desc)?;
            let dg = host.roots().pin(desc_obj);
            host.define_own_property(
                out,
                &k,
                PropertyDescriptor {
                    value: Some(desc_obj),
                    writable: Some(true),
                    enumerable: Some(true),
                    configurable: Some(true),
                    ..Default::default()
                },
            )?;
            drop(dg);
        }
    }
    drop(og);
    drop(guard);
    Ok(out)
}

fn object_define_property(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Err(HostError::TypeError(
            "Object.defineProperty called on non-object".to_string(),
        ));
    }
    let guard = host.roots().pin(obj);
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let desc = object_to_descriptor(host, args.get(2).copied().unwrap_or(Value::UNDEFINED))?;
    if !host.define_own_property(obj, &pk, desc)? {
        return Err(HostError::TypeError(
            "Cannot define property on object".to_string(),
        ));
    }
    drop(guard);
    Ok(obj)
}

fn apply_define_properties(
    host: &mut dyn BuiltinHost,
    obj: Value,
    props: Value,
) -> Result<(), HostError> {
    let props_obj = to_object(host, props)?;
    let pg = host.roots().pin(props_obj);
    let keys = own_string_keys(host, props_obj, true)?;
    for k in keys {
        let desc_val = host.get_property(props_obj, &k)?;
        let desc = object_to_descriptor(host, desc_val)?;
        host.define_own_property(obj, &k, desc)?;
    }
    drop(pg);
    Ok(())
}

fn object_define_properties(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Err(HostError::TypeError(
            "Object.defineProperties called on non-object".to_string(),
        ));
    }
    let guard = host.roots().pin(obj);
    apply_define_properties(host, obj, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    drop(guard);
    Ok(obj)
}

fn object_get_prototype_of(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(host.get_prototype(obj))
}

fn object_set_prototype_of(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    require_object_coercible(obj)?;
    let proto = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if !proto.is_null() && !host.is_object(proto) && !host.is_callable(proto) {
        return Err(HostError::TypeError(
            "Object prototype may only be an Object or null".to_string(),
        ));
    }
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Ok(obj);
    }
    if !host.set_prototype(obj, proto)? {
        return Err(HostError::TypeError("Cyclic __proto__ value".to_string()));
    }
    Ok(obj)
}

fn object_is(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let a = args.first().copied().unwrap_or(Value::UNDEFINED);
    let b = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    Ok(Value::from_bool(same_value(host, a, b)))
}

fn object_freeze(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if host.is_object(obj) || host.is_callable(obj) {
        set_data_prop(host, obj, "\0frozen", Value::TRUE, false, false, false)?;
        set_data_prop(host, obj, "\0sealed", Value::TRUE, false, false, false)?;
        set_data_prop(host, obj, "\0nonext", Value::TRUE, false, false, false)?;
    }
    Ok(obj)
}

fn object_seal(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if host.is_object(obj) || host.is_callable(obj) {
        set_data_prop(host, obj, "\0sealed", Value::TRUE, false, false, false)?;
        set_data_prop(host, obj, "\0nonext", Value::TRUE, false, false, false)?;
    }
    Ok(obj)
}

fn object_prevent_extensions(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if host.is_object(obj) || host.is_callable(obj) {
        set_data_prop(host, obj, "\0nonext", Value::TRUE, false, false, false)?;
    }
    Ok(obj)
}

fn object_is_frozen(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Ok(Value::TRUE);
    }
    Ok(Value::from_bool(
        host.has_own_property(obj, &key("\0frozen")),
    ))
}

fn object_is_sealed(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Ok(Value::TRUE);
    }
    Ok(Value::from_bool(
        host.has_own_property(obj, &key("\0sealed")),
    ))
}

fn object_is_extensible(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_object(obj) && !host.is_callable(obj) {
        return Ok(Value::FALSE);
    }
    Ok(Value::from_bool(
        !host.has_own_property(obj, &key("\0nonext")),
    ))
}

fn object_group_by(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let items = args.first().copied().unwrap_or(Value::UNDEFINED);
    let cb = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    require_object_coercible(items)?;
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "Callback is not a function".to_string(),
        ));
    }
    let len_val = host.get_property(items, &key("length"))?;
    let len = crate::helpers::to_length(host, len_val)?;
    let out = host.alloc_object(Value::NULL)?;
    let og = host.roots().pin(out);
    let mut groups: HashMap<Vec<u16>, Vec<Value>> = HashMap::new();
    let mut order: Vec<Vec<u16>> = Vec::new();
    for i in 0..len {
        let item = host.get_property(items, &PropertyKey::from_utf8(&i.to_string()))?;
        let ig = host.roots().pin(item);
        let k = host.call(cb, Value::UNDEFINED, &[item, Value::from_f64(i as f64)])?;
        let pk = host.to_property_key(k)?;
        let u = pk.as_utf16().to_vec();
        if !groups.contains_key(&u) {
            order.push(u.clone());
            groups.insert(u.clone(), Vec::new());
        }
        groups.get_mut(&u).expect("group exists").push(item);
        drop(ig);
    }
    for u in order {
        let list = &groups[&u];
        let arr = host.alloc_array(list.len())?;
        let ag = host.roots().pin(arr);
        for (idx, &item) in list.iter().enumerate() {
            host.set_property(arr, &PropertyKey::from_utf8(&idx.to_string()), item)?;
        }
        host.define_own_property(
            out,
            &PropertyKey::from_utf16(&u),
            PropertyDescriptor {
                value: Some(arr),
                writable: Some(true),
                enumerable: Some(true),
                configurable: Some(true),
                ..Default::default()
            },
        )?;
        drop(ag);
    }
    drop(og);
    Ok(out)
}

fn object_proto_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if this.is_undefined() {
        return host.intern_utf8("[object Undefined]");
    }
    if this.is_null() {
        return host.intern_utf8("[object Null]");
    }
    if this.as_bool().is_some() {
        return host.intern_utf8("[object Boolean]");
    }
    if this.as_f64().is_ok() {
        return host.intern_utf8("[object Number]");
    }
    if is_string_value(host, this) {
        return host.intern_utf8("[object String]");
    }
    if is_symbol(host, this) {
        return host.intern_utf8("[object Symbol]");
    }
    if host.is_callable(this) {
        return host.intern_utf8("[object Function]");
    }
    let tag = if let Some(cell) = this.as_cell() {
        match host.heap().get(cell).map(|c| c.data()) {
            Some(atom_objects::HeapCell::Array(_)) => "Array",
            _ => "Object",
        }
    } else {
        "Object"
    };
    host.intern_utf8(&format!("[object {tag}]"))
}

fn object_proto_to_locale_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let to_str = host.get_property(this, &key("toString"))?;
    host.call(to_str, this, args)
}

fn object_proto_value_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    to_object(host, this)
}

fn object_proto_has_own_property(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, this)?;
    let pk = host.to_property_key(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_bool(host.has_own_property(obj, &pk)))
}

fn object_proto_is_prototype_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut v = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_object(v) && !host.is_callable(v) {
        return Ok(Value::FALSE);
    }
    let obj = to_object(host, this)?;
    loop {
        v = host.get_prototype(v);
        if v.is_null() || v.is_undefined() {
            return Ok(Value::FALSE);
        }
        if v == obj {
            return Ok(Value::TRUE);
        }
    }
}

fn object_proto_prop_is_enum(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let obj = to_object(host, this)?;
    let pk = host.to_property_key(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let is_enum = host
        .get_own_property_descriptor(obj, &pk)
        .map(|d| d.enumerable.unwrap_or(true))
        .unwrap_or(false);
    Ok(Value::from_bool(is_enum))
}

#[allow(dead_code)]
fn _unused(_c: CellId) {}
