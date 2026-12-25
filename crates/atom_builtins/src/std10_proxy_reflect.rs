use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{
    BuiltinHost, BuiltinPayload, HeapCell, HostError, PropertyDescriptor, PropertyKey,
};
use atom_value::{CellId, Value};

use crate::helpers::{key, set_ctor_prop, set_data_prop, set_fn, to_length};

#[derive(Debug)]
pub struct ProxyData {
    pub target: Option<Value>,
    pub handler: Option<Value>,
}

impl BuiltinPayload for ProxyData {
    fn trace(&self, tracer: &mut Tracer) {
        if let Some(t) = self.target {
            tracer.mark_value(t);
        }
        if let Some(h) = self.handler {
            tracer.mark_value(h);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn install_proxy_reflect(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();

    let proxy_ctor_fn = host.register_native("Proxy", 2, true, proxy_ctor)?;
    let pg = host.roots().pin(proxy_ctor_fn);
    set_fn(host, proxy_ctor_fn, "revocable", 2, proxy_revocable)?;
    set_data_prop(host, global, "Proxy", proxy_ctor_fn, true, false, true)?;
    drop(pg);

    let reflect = host.alloc_object(host.intrinsics().object_proto)?;
    let rg = host.roots().pin(reflect);
    set_fn(host, reflect, "apply", 3, reflect_apply)?;
    set_fn(host, reflect, "construct", 2, reflect_construct)?;
    set_fn(host, reflect, "defineProperty", 3, reflect_define_property)?;
    set_fn(host, reflect, "deleteProperty", 2, reflect_delete_property)?;
    set_fn(host, reflect, "get", 2, reflect_get)?;
    set_fn(
        host,
        reflect,
        "getOwnPropertyDescriptor",
        2,
        reflect_get_own_prop_desc,
    )?;
    set_fn(host, reflect, "getPrototypeOf", 1, reflect_get_prototype_of)?;
    set_fn(host, reflect, "has", 2, reflect_has)?;
    set_fn(host, reflect, "isExtensible", 1, reflect_is_extensible)?;
    set_fn(host, reflect, "ownKeys", 1, reflect_own_keys)?;
    set_fn(
        host,
        reflect,
        "preventExtensions",
        1,
        reflect_prevent_extensions,
    )?;
    set_fn(host, reflect, "set", 3, reflect_set)?;
    set_fn(host, reflect, "setPrototypeOf", 2, reflect_set_prototype_of)?;
    set_data_prop(host, global, "Reflect", reflect, true, false, true)?;
    drop(rg);
    let _ = set_ctor_prop;
    Ok(())
}

fn require_obj(host: &dyn BuiltinHost, val: Value, msg: &str) -> Result<Value, HostError> {
    if !host.is_object(val) && !host.is_callable(val) {
        return Err(HostError::TypeError(msg.to_string()));
    }
    Ok(val)
}

pub fn is_proxy(host: &dyn BuiltinHost, val: Value) -> bool {
    val.as_cell()
        .and_then(|c| host.heap().get(c))
        .is_some_and(|c| match c.data() {
            HeapCell::Builtin(b) => b.as_any().is::<ProxyData>(),
            _ => false,
        })
}

fn proxy_parts(host: &dyn BuiltinHost, proxy: Value) -> Result<(Value, Value), HostError> {
    let id = proxy
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Not a Proxy".to_string()))?;
    let c = host
        .heap()
        .get(id)
        .ok_or_else(|| HostError::TypeError("Not a Proxy".to_string()))?;
    let HeapCell::Builtin(b) = c.data() else {
        return Err(HostError::TypeError("Not a Proxy".to_string()));
    };
    let p = b
        .as_any()
        .downcast_ref::<ProxyData>()
        .ok_or_else(|| HostError::TypeError("Not a Proxy".to_string()))?;
    match (p.target, p.handler) {
        (Some(t), Some(h)) => Ok((t, h)),
        _ => Err(HostError::TypeError(
            "Cannot perform operation on a proxy that has been revoked".to_string(),
        )),
    }
}

fn proxy_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Cannot create proxy with a non-object as target",
    )?;
    let handler = require_obj(
        host,
        args.get(1).copied().unwrap_or(Value::UNDEFINED),
        "Cannot create proxy with a non-object as handler",
    )?;
    let tg = host.roots().pin(target);
    let hg = host.roots().pin(handler);
    let p = host.alloc_builtin(
        Box::new(ProxyData {
            target: Some(target),
            handler: Some(handler),
        }),
        host.intrinsics().object_proto,
    )?;
    drop(hg);
    drop(tg);
    Ok(p)
}

fn proxy_revocable(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let proxy = proxy_ctor(host, Value::UNDEFINED, args)?;
    let pg = host.roots().pin(proxy);
    let revoke = host.register_native("revoke", 0, false, proxy_revoke_fn)?;
    let rg = host.roots().pin(revoke);
    set_data_prop(host, revoke, "\0revoked_proxy", proxy, false, false, false)?;
    let out = host.alloc_object(host.intrinsics().object_proto)?;
    let og = host.roots().pin(out);
    set_data_prop(host, out, "proxy", proxy, true, true, true)?;
    set_data_prop(host, out, "revoke", revoke, true, true, true)?;
    drop(og);
    drop(rg);
    drop(pg);
    Ok(out)
}

pub fn revoke_proxy(host: &mut dyn BuiltinHost, proxy: Value) -> Result<(), HostError> {
    let id: CellId = proxy
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Not a Proxy".to_string()))?;
    let c = host
        .heap_mut()
        .get_mut(id)
        .ok_or_else(|| HostError::TypeError("Not a Proxy".to_string()))?;
    if let HeapCell::Builtin(b) = c.data_mut() {
        if let Some(p) = b.as_any_mut().downcast_mut::<ProxyData>() {
            p.target = None;
            p.handler = None;
        }
    }
    Ok(())
}

fn proxy_revoke_fn(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if is_proxy(host, this) {
        revoke_proxy(host, this)?;
    }
    Ok(Value::UNDEFINED)
}

pub fn proxy_get(
    host: &mut dyn BuiltinHost,
    proxy: Value,
    prop: &PropertyKey,
    receiver: Value,
) -> Result<Value, HostError> {
    let (target, handler) = proxy_parts(host, proxy)?;
    let trap = host.get_property(handler, &key("get"))?;
    if trap.is_undefined() {
        return if is_proxy(host, target) {
            proxy_get(host, target, prop, receiver)
        } else {
            host.get_property(target, prop)
        };
    }
    if !host.is_callable(trap) {
        return Err(HostError::TypeError(
            "'get' on proxy: trap is not a function".to_string(),
        ));
    }
    let pk = host.intern_utf16(prop.as_utf16())?;
    let res = host.call(trap, handler, &[target, pk, receiver])?;
    // Invariante: se propriedade própria não configurável e não gravável existe, o resultado deve ser igual
    if let Some(desc) = host.get_own_property_descriptor(target, prop) {
        if desc.configurable == Some(false) && desc.writable == Some(false) {
            if let Some(v) = desc.value {
                if !crate::helpers::same_value(host, res, v) {
                    return Err(HostError::TypeError(
                        "'get' on proxy: property is read-only and non-configurable".to_string(),
                    ));
                }
            }
        }
    }
    Ok(res)
}

pub fn proxy_set(
    host: &mut dyn BuiltinHost,
    proxy: Value,
    prop: &PropertyKey,
    val: Value,
    receiver: Value,
) -> Result<bool, HostError> {
    let (target, handler) = proxy_parts(host, proxy)?;
    let trap = host.get_property(handler, &key("set"))?;
    if trap.is_undefined() {
        return if is_proxy(host, target) {
            proxy_set(host, target, prop, val, receiver)
        } else {
            host.set_property(target, prop, val)
        };
    }
    if !host.is_callable(trap) {
        return Err(HostError::TypeError(
            "'set' on proxy: trap is not a function".to_string(),
        ));
    }
    let pk = host.intern_utf16(prop.as_utf16())?;
    let res = host.call(trap, handler, &[target, pk, val, receiver])?;
    let ok = host.to_boolean(res);
    if ok {
        if let Some(desc) = host.get_own_property_descriptor(target, prop) {
            if desc.configurable == Some(false) && desc.writable == Some(false) {
                if let Some(v) = desc.value {
                    if !crate::helpers::same_value(host, val, v) {
                        return Err(HostError::TypeError(
                            "'set' on proxy: trap returned true for read-only non-configurable property".to_string(),
                        ));
                    }
                }
            }
        }
    }
    Ok(ok)
}

pub fn proxy_has(
    host: &mut dyn BuiltinHost,
    proxy: Value,
    prop: &PropertyKey,
) -> Result<bool, HostError> {
    let (target, handler) = proxy_parts(host, proxy)?;
    let trap = host.get_property(handler, &key("has"))?;
    if trap.is_undefined() {
        return if is_proxy(host, target) {
            proxy_has(host, target, prop)
        } else {
            host.has_property(target, prop)
        };
    }
    if !host.is_callable(trap) {
        return Err(HostError::TypeError(
            "'has' on proxy: trap is not a function".to_string(),
        ));
    }
    let pk = host.intern_utf16(prop.as_utf16())?;
    let res = host.call(trap, handler, &[target, pk])?;
    let ok = host.to_boolean(res);
    if !ok {
        if let Some(desc) = host.get_own_property_descriptor(target, prop) {
            if desc.configurable == Some(false) {
                return Err(HostError::TypeError(
                    "'has' on proxy: trap returned false for non-configurable property".to_string(),
                ));
            }
        }
    }
    Ok(ok)
}

pub fn proxy_delete(
    host: &mut dyn BuiltinHost,
    proxy: Value,
    prop: &PropertyKey,
) -> Result<bool, HostError> {
    let (target, handler) = proxy_parts(host, proxy)?;
    let trap = host.get_property(handler, &key("deleteProperty"))?;
    if trap.is_undefined() {
        return host.delete_property(target, prop);
    }
    if !host.is_callable(trap) {
        return Err(HostError::TypeError(
            "'deleteProperty' on proxy: trap is not a function".to_string(),
        ));
    }
    let pk = host.intern_utf16(prop.as_utf16())?;
    let res = host.call(trap, handler, &[target, pk])?;
    let ok = host.to_boolean(res);
    if ok {
        if let Some(desc) = host.get_own_property_descriptor(target, prop) {
            if desc.configurable == Some(false) {
                return Err(HostError::TypeError(
                    "'deleteProperty' on proxy: trap returned true for non-configurable property"
                        .to_string(),
                ));
            }
        }
    }
    Ok(ok)
}

fn reflect_apply(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(target) {
        return Err(HostError::TypeError(
            "Reflect.apply target is not callable".to_string(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let arg_list = require_obj(
        host,
        args.get(2).copied().unwrap_or(Value::UNDEFINED),
        "CreateListFromArrayLike called on non-object",
    )?;
    let len_v = host.get_property(arg_list, &key("length"))?;
    let len = to_length(host, len_v)?;
    let mut call_args = Vec::with_capacity(len);
    for i in 0..len {
        call_args.push(host.get_property(arg_list, &PropertyKey::from_utf8(&i.to_string()))?);
    }
    host.call(target, this_arg, &call_args)
}

fn reflect_construct(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_constructor(target) {
        return Err(HostError::TypeError(
            "Reflect.construct target is not a constructor".to_string(),
        ));
    }
    let arg_list = require_obj(
        host,
        args.get(1).copied().unwrap_or(Value::UNDEFINED),
        "CreateListFromArrayLike called on non-object",
    )?;
    let new_target = args.get(2).copied().unwrap_or(target);
    if !host.is_constructor(new_target) {
        return Err(HostError::TypeError(
            "Reflect.construct newTarget is not a constructor".to_string(),
        ));
    }
    let len_v = host.get_property(arg_list, &key("length"))?;
    let len = to_length(host, len_v)?;
    let mut call_args = Vec::with_capacity(len);
    for i in 0..len {
        call_args.push(host.get_property(arg_list, &PropertyKey::from_utf8(&i.to_string()))?);
    }
    host.construct(target, &call_args, new_target)
}

fn reflect_get(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.get called on non-object",
    )?;
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let receiver = args.get(2).copied().unwrap_or(target);
    if is_proxy(host, target) {
        proxy_get(host, target, &pk, receiver)
    } else {
        host.get_property(target, &pk)
    }
}

fn reflect_set(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.set called on non-object",
    )?;
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let val = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let receiver = args.get(3).copied().unwrap_or(target);
    let ok = if is_proxy(host, target) {
        proxy_set(host, target, &pk, val, receiver)?
    } else {
        host.set_property(target, &pk, val)?
    };
    Ok(Value::from_bool(ok))
}

fn reflect_has(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.has called on non-object",
    )?;
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let ok = if is_proxy(host, target) {
        proxy_has(host, target, &pk)?
    } else {
        host.has_property(target, &pk)?
    };
    Ok(Value::from_bool(ok))
}

fn reflect_delete_property(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.deleteProperty called on non-object",
    )?;
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let ok = if is_proxy(host, target) {
        proxy_delete(host, target, &pk)?
    } else {
        host.delete_property(target, &pk)?
    };
    Ok(Value::from_bool(ok))
}

fn reflect_define_property(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.defineProperty called on non-object",
    )?;
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let attr = require_obj(
        host,
        args.get(2).copied().unwrap_or(Value::UNDEFINED),
        "Property description must be an object",
    )?;
    let mut desc = PropertyDescriptor::default();
    if host.has_property(attr, &key("value"))? {
        desc.value = Some(host.get_property(attr, &key("value"))?);
    }
    if host.has_property(attr, &key("writable"))? {
        let v = host.get_property(attr, &key("writable"))?;
        desc.writable = Some(host.to_boolean(v));
    }
    if host.has_property(attr, &key("enumerable"))? {
        let v = host.get_property(attr, &key("enumerable"))?;
        desc.enumerable = Some(host.to_boolean(v));
    }
    if host.has_property(attr, &key("configurable"))? {
        let v = host.get_property(attr, &key("configurable"))?;
        desc.configurable = Some(host.to_boolean(v));
    }
    Ok(Value::from_bool(
        host.define_own_property(target, &pk, desc)?,
    ))
}

fn reflect_get_own_prop_desc(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.getOwnPropertyDescriptor called on non-object",
    )?;
    let pk = host.to_property_key(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let Some(desc) = host.get_own_property_descriptor(target, &pk) else {
        return Ok(Value::UNDEFINED);
    };
    let obj = host.alloc_object(host.intrinsics().object_proto)?;
    let g = host.roots().pin(obj);
    if let Some(v) = desc.value {
        set_data_prop(host, obj, "value", v, true, true, true)?;
    }
    if let Some(w) = desc.writable {
        set_data_prop(host, obj, "writable", Value::from_bool(w), true, true, true)?;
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
    drop(g);
    Ok(obj)
}

fn reflect_get_prototype_of(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.getPrototypeOf called on non-object",
    )?;
    if is_proxy(host, target) {
        let (t, h) = proxy_parts(host, target)?;
        let trap = host.get_property(h, &key("getPrototypeOf"))?;
        if !trap.is_undefined() {
            if !host.is_callable(trap) {
                return Err(HostError::TypeError(
                    "'getPrototypeOf' on proxy: trap is not a function".to_string(),
                ));
            }
            return host.call(trap, h, &[t]);
        }
        return Ok(host.get_prototype(t));
    }
    Ok(host.get_prototype(target))
}

fn reflect_set_prototype_of(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.setPrototypeOf called on non-object",
    )?;
    let proto = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if !proto.is_null() && !host.is_object(proto) && !host.is_callable(proto) {
        return Err(HostError::TypeError(
            "Object prototype may only be an Object or null".to_string(),
        ));
    }
    Ok(Value::from_bool(host.set_prototype(target, proto)?))
}

fn reflect_is_extensible(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.isExtensible called on non-object",
    )?;
    Ok(Value::from_bool(
        !host.has_own_property(target, &key("\0nonext")),
    ))
}

fn reflect_prevent_extensions(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.preventExtensions called on non-object",
    )?;
    set_data_prop(host, target, "\0nonext", Value::TRUE, false, false, false)?;
    Ok(Value::TRUE)
}

fn reflect_own_keys(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target = require_obj(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
        "Reflect.ownKeys called on non-object",
    )?;
    let keys: Vec<PropertyKey> = host
        .own_keys(target)?
        .into_iter()
        .filter(|k| k.as_utf16().first() != Some(&0))
        .collect();
    let arr = host.alloc_array(keys.len())?;
    let g = host.roots().pin(arr);
    for (i, k) in keys.iter().enumerate() {
        let s = host.intern_utf16(k.as_utf16())?;
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), s)?;
    }
    drop(g);
    Ok(arr)
}
