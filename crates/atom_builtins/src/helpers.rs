use atom_objects::{
    BuiltinHost, HeapCell, HostError, NativeFn, PrimitiveHint, PropertyDescriptor, PropertyKey,
};
use atom_value::Value;

pub fn key(s: &str) -> PropertyKey {
    PropertyKey::from_utf8(s)
}

pub fn set_fn(
    host: &mut dyn BuiltinHost,
    target: Value,
    name: &str,
    length: u16,
    func: NativeFn,
) -> Result<Value, HostError> {
    let f = host.register_native(name, length, false, func)?;
    let guard = host.roots().pin(f);
    host.define_own_property(
        target,
        &key(name),
        PropertyDescriptor {
            value: Some(f),
            writable: Some(true),
            enumerable: Some(false),
            configurable: Some(true),
            ..Default::default()
        },
    )?;
    drop(guard);
    Ok(f)
}

pub fn set_ctor_prop(
    host: &mut dyn BuiltinHost,
    global: Value,
    name: &str,
    length: u16,
    func: NativeFn,
    proto: Value,
) -> Result<Value, HostError> {
    let ctor = host.register_native(name, length, true, func)?;
    let guard = host.roots().pin(ctor);
    host.define_own_property(
        ctor,
        &key("prototype"),
        PropertyDescriptor {
            value: Some(proto),
            writable: Some(false),
            enumerable: Some(false),
            configurable: Some(false),
            ..Default::default()
        },
    )?;
    host.define_own_property(
        proto,
        &key("constructor"),
        PropertyDescriptor {
            value: Some(ctor),
            writable: Some(true),
            enumerable: Some(false),
            configurable: Some(true),
            ..Default::default()
        },
    )?;
    host.define_own_property(
        global,
        &key(name),
        PropertyDescriptor {
            value: Some(ctor),
            writable: Some(true),
            enumerable: Some(false),
            configurable: Some(true),
            ..Default::default()
        },
    )?;
    drop(guard);
    Ok(ctor)
}

pub fn set_data_prop(
    host: &mut dyn BuiltinHost,
    target: Value,
    name: &str,
    value: Value,
    writable: bool,
    enumerable: bool,
    configurable: bool,
) -> Result<(), HostError> {
    host.define_own_property(
        target,
        &key(name),
        PropertyDescriptor {
            value: Some(value),
            writable: Some(writable),
            enumerable: Some(enumerable),
            configurable: Some(configurable),
            ..Default::default()
        },
    )?;
    Ok(())
}

pub fn require_object_coercible(value: Value) -> Result<(), HostError> {
    if value.is_undefined() || value.is_null() {
        return Err(HostError::TypeError(
            "Cannot convert undefined or null to object".to_string(),
        ));
    }
    Ok(())
}

pub fn is_symbol(host: &dyn BuiltinHost, value: Value) -> bool {
    value
        .as_cell()
        .and_then(|id| host.heap().get(id))
        .is_some_and(|cell| matches!(cell.data(), HeapCell::Symbol(_)))
}

pub fn is_bigint(host: &dyn BuiltinHost, value: Value) -> bool {
    value
        .as_cell()
        .and_then(|id| host.heap().get(id))
        .is_some_and(|cell| matches!(cell.data(), HeapCell::BigInt(_)))
}

pub fn is_string_value(host: &dyn BuiltinHost, value: Value) -> bool {
    value
        .as_cell()
        .and_then(|id| host.heap().get(id))
        .is_some_and(|cell| matches!(cell.data(), HeapCell::String(_)))
}

pub fn to_integer_or_infinity(host: &mut dyn BuiltinHost, value: Value) -> Result<f64, HostError> {
    let n = host.to_number(value)?;
    if n.is_nan() || n == 0.0 {
        return Ok(0.0);
    }
    if n.is_infinite() {
        return Ok(n);
    }
    Ok(n.trunc())
}

pub fn to_length(host: &mut dyn BuiltinHost, value: Value) -> Result<usize, HostError> {
    let len = to_integer_or_infinity(host, value)?;
    if len <= 0.0 {
        return Ok(0);
    }
    let max = 9_007_199_254_740_991.0_f64;
    let clamped = len.min(max);
    Ok(clamped as usize)
}

pub fn to_int32(host: &mut dyn BuiltinHost, value: Value) -> Result<i32, HostError> {
    let n = host.to_number(value)?;
    if !n.is_finite() || n == 0.0 {
        return Ok(0);
    }
    let int = n.trunc().rem_euclid(4_294_967_296.0);
    if int >= 2_147_483_648.0 {
        Ok((int - 4_294_967_296.0) as i32)
    } else {
        Ok(int as i32)
    }
}

pub fn to_uint32(host: &mut dyn BuiltinHost, value: Value) -> Result<u32, HostError> {
    let n = host.to_number(value)?;
    if !n.is_finite() || n == 0.0 {
        return Ok(0);
    }
    Ok(n.trunc().rem_euclid(4_294_967_296.0) as u32)
}

pub fn to_string_units(host: &mut dyn BuiltinHost, value: Value) -> Result<Vec<u16>, HostError> {
    let str_val = host.to_string(value)?;
    Ok(host.string_units(str_val).unwrap_or_default())
}

pub fn value_to_utf8(host: &mut dyn BuiltinHost, value: Value) -> Result<String, HostError> {
    let units = to_string_units(host, value)?;
    Ok(String::from_utf16_lossy(&units))
}

pub fn same_value(host: &dyn BuiltinHost, a: Value, b: Value) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(na), Ok(nb)) = (a.as_f64(), b.as_f64()) {
        if na.is_nan() && nb.is_nan() {
            return true;
        }
        if na == 0.0 && nb == 0.0 {
            return na.is_sign_negative() == nb.is_sign_negative();
        }
        return na == nb;
    }
    if is_string_value(host, a) && is_string_value(host, b) {
        return host.string_units(a) == host.string_units(b);
    }
    if is_bigint(host, a) && is_bigint(host, b) {
        if let (Some(ca), Some(cb)) = (a.as_cell(), b.as_cell()) {
            if let (Some(HeapCell::BigInt(ba)), Some(HeapCell::BigInt(bb))) = (
                host.heap().get(ca).map(|c| c.data()),
                host.heap().get(cb).map(|c| c.data()),
            ) {
                return ba == bb;
            }
        }
    }
    false
}

pub fn same_value_zero(host: &dyn BuiltinHost, a: Value, b: Value) -> bool {
    if let (Ok(na), Ok(nb)) = (a.as_f64(), b.as_f64()) {
        if na.is_nan() && nb.is_nan() {
            return true;
        }
        return na == nb;
    }
    same_value(host, a, b)
}

pub fn format_number_js(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    let mut buf = ryu_js::Buffer::new();
    buf.format(n).to_string()
}

pub fn to_primitive_default(host: &mut dyn BuiltinHost, value: Value) -> Result<Value, HostError> {
    host.to_primitive(value, PrimitiveHint::Default)
}
