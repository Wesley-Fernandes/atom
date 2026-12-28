//! Métodos legados do `Object.prototype` do Anexo B:
//! `__defineGetter__`, `__defineSetter__`, `__lookupGetter__` e `__lookupSetter__`.

use atom_objects::{BuiltinHost, HostError, PropertyDescriptor};
use atom_value::Value;

use crate::helpers::{require_object_coercible, set_data_prop, set_fn};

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

pub(crate) fn install_object_annexb(
    host: &mut dyn BuiltinHost,
    obj_proto: Value,
) -> Result<(), HostError> {
    set_fn(host, obj_proto, "__defineGetter__", 2, define_getter)?;
    set_fn(host, obj_proto, "__defineSetter__", 2, define_setter)?;
    set_fn(host, obj_proto, "__lookupGetter__", 1, lookup_getter)?;
    set_fn(host, obj_proto, "__lookupSetter__", 1, lookup_setter)?;
    Ok(())
}

fn define_accessor(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
    getter: bool,
) -> Result<Value, HostError> {
    let obj = to_object(host, this)?;
    let guard = host.roots().pin(obj);
    let accessor = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(accessor) {
        return Err(HostError::TypeError(if getter {
            "Getter must be a function".to_string()
        } else {
            "Setter must be a function".to_string()
        }));
    }
    let pk = host.to_property_key(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let desc = if getter {
        PropertyDescriptor {
            get: Some(accessor),
            enumerable: Some(true),
            configurable: Some(true),
            ..Default::default()
        }
    } else {
        PropertyDescriptor {
            set: Some(accessor),
            enumerable: Some(true),
            configurable: Some(true),
            ..Default::default()
        }
    };
    let ok = host.define_own_property(obj, &pk, desc)?;
    drop(guard);
    if !ok {
        return Err(HostError::TypeError(
            "Cannot define property on object".to_string(),
        ));
    }
    Ok(Value::UNDEFINED)
}

fn define_getter(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    define_accessor(host, this, args, true)
}

fn define_setter(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    define_accessor(host, this, args, false)
}

fn lookup_getter(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    lookup_accessor(host, this, args, true)
}

fn lookup_setter(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    lookup_accessor(host, this, args, false)
}

fn lookup_accessor(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
    getter: bool,
) -> Result<Value, HostError> {
    let mut obj = to_object(host, this)?;
    let mut guards = vec![host.roots().pin(obj)];
    let pk = host.to_property_key(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    loop {
        if let Some(desc) = host.get_own_property_descriptor(obj, &pk) {
            let result = if desc.get.is_some() || desc.set.is_some() {
                if getter {
                    desc.get.unwrap_or(Value::UNDEFINED)
                } else {
                    desc.set.unwrap_or(Value::UNDEFINED)
                }
            } else {
                Value::UNDEFINED
            };
            drop(guards);
            return Ok(result);
        }
        let proto = host.get_prototype(obj);
        if proto.is_null() {
            drop(guards);
            return Ok(Value::UNDEFINED);
        }
        obj = proto;
        guards.push(host.roots().pin(obj));
    }
}
