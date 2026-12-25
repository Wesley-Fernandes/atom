use std::cmp::Ordering;

use atom_objects::{BuiltinHost, HeapCell, HostError, PropertyKey};
use atom_value::Value;

use crate::helpers::{
    key, require_object_coercible, same_value_zero, set_ctor_prop, set_fn, to_integer_or_infinity,
    to_length, to_string_units,
};

pub fn install_array(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let arr_proto = host.intrinsics().array_proto;

    set_fn(host, arr_proto, "at", 1, array_at)?;
    set_fn(host, arr_proto, "concat", 1, array_concat)?;
    set_fn(host, arr_proto, "copyWithin", 2, array_copy_within)?;
    set_fn(host, arr_proto, "every", 1, array_every)?;
    set_fn(host, arr_proto, "fill", 1, array_fill)?;
    set_fn(host, arr_proto, "filter", 1, array_filter)?;
    set_fn(host, arr_proto, "find", 1, array_find)?;
    set_fn(host, arr_proto, "findIndex", 1, array_find_index)?;
    set_fn(host, arr_proto, "findLast", 1, array_find_last)?;
    set_fn(host, arr_proto, "findLastIndex", 1, array_find_last_index)?;
    set_fn(host, arr_proto, "flat", 0, array_flat)?;
    set_fn(host, arr_proto, "flatMap", 1, array_flat_map)?;
    set_fn(host, arr_proto, "forEach", 1, array_for_each)?;
    set_fn(host, arr_proto, "includes", 1, array_includes)?;
    set_fn(host, arr_proto, "indexOf", 1, array_index_of)?;
    set_fn(host, arr_proto, "join", 1, array_join)?;
    set_fn(host, arr_proto, "lastIndexOf", 1, array_last_index_of)?;
    set_fn(host, arr_proto, "map", 1, array_map)?;
    set_fn(host, arr_proto, "pop", 0, array_pop)?;
    set_fn(host, arr_proto, "push", 1, array_push)?;
    set_fn(host, arr_proto, "reduce", 1, array_reduce)?;
    set_fn(host, arr_proto, "reduceRight", 1, array_reduce_right)?;
    set_fn(host, arr_proto, "reverse", 0, array_reverse)?;
    set_fn(host, arr_proto, "shift", 0, array_shift)?;
    set_fn(host, arr_proto, "slice", 2, array_slice)?;
    set_fn(host, arr_proto, "some", 1, array_some)?;
    set_fn(host, arr_proto, "sort", 1, array_sort)?;
    set_fn(host, arr_proto, "splice", 2, array_splice)?;
    set_fn(host, arr_proto, "toReversed", 0, array_to_reversed)?;
    set_fn(host, arr_proto, "toSorted", 1, array_to_sorted)?;
    set_fn(host, arr_proto, "toSpliced", 2, array_to_spliced)?;
    set_fn(host, arr_proto, "toString", 0, array_to_string)?;
    set_fn(host, arr_proto, "unshift", 1, array_unshift)?;
    set_fn(host, arr_proto, "with", 2, array_with)?;

    let ctor = set_ctor_prop(host, global, "Array", 1, array_ctor, arr_proto)?;
    let guard = host.roots().pin(ctor);
    set_fn(host, ctor, "isArray", 1, array_is_array)?;
    set_fn(host, ctor, "from", 1, array_from)?;
    set_fn(host, ctor, "of", 0, array_of)?;
    drop(guard);
    Ok(())
}

fn is_array_value(host: &dyn BuiltinHost, val: Value) -> bool {
    val.as_cell()
        .and_then(|c| host.heap().get(c))
        .is_some_and(|c| matches!(c.data(), HeapCell::Array(_)))
}

fn idx_key(i: usize) -> PropertyKey {
    PropertyKey::from_utf8(&i.to_string())
}

fn get_len(host: &mut dyn BuiltinHost, obj: Value) -> Result<usize, HostError> {
    let v = host.get_property(obj, &key("length"))?;
    to_length(host, v)
}

fn set_len(host: &mut dyn BuiltinHost, obj: Value, len: usize) -> Result<(), HostError> {
    host.set_property(obj, &key("length"), Value::from_f64(len as f64))?;
    Ok(())
}

fn resolve_index(rel: f64, len: usize) -> usize {
    if rel < 0.0 {
        let off = (-rel).min(len as f64) as usize;
        len - off
    } else {
        (rel as usize).min(len)
    }
}

fn array_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    if args.len() == 1 {
        if let Ok(n) = args[0].as_f64() {
            if !n.is_finite() || n.trunc() != n || n < 0.0 || n > f64::from(u32::MAX) {
                return Err(HostError::RangeError("Invalid array length".to_string()));
            }
            return host.alloc_array(n as usize);
        }
    }
    let arr = host.alloc_array(args.len())?;
    let guard = host.roots().pin(arr);
    for (i, &val) in args.iter().enumerate() {
        host.set_property(arr, &idx_key(i), val)?;
    }
    drop(guard);
    Ok(arr)
}

fn array_is_array(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    Ok(Value::from_bool(is_array_value(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
    )))
}

fn array_of(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let arr = host.alloc_array(args.len())?;
    let guard = host.roots().pin(arr);
    for (i, &val) in args.iter().enumerate() {
        host.set_property(arr, &idx_key(i), val)?;
    }
    drop(guard);
    Ok(arr)
}

fn array_from(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let items = args.first().copied().unwrap_or(Value::UNDEFINED);
    require_object_coercible(items)?;
    let map_fn = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let has_map = !map_fn.is_undefined();
    if has_map && !host.is_callable(map_fn) {
        return Err(HostError::TypeError(
            "Array.from mapFn is not a function".to_string(),
        ));
    }
    let this_arg = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let len = get_len(host, items)?;
    let arr = host.alloc_array(len)?;
    let guard = host.roots().pin(arr);
    for i in 0..len {
        let val = host.get_property(items, &idx_key(i))?;
        let mapped = if has_map {
            host.call(map_fn, this_arg, &[val, Value::from_f64(i as f64)])?
        } else {
            val
        };
        let mg = host.roots().pin(mapped);
        host.set_property(arr, &idx_key(i), mapped)?;
        drop(mg);
    }
    drop(guard);
    Ok(arr)
}

fn array_at(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)? as isize;
    let rel = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let k = if rel >= 0.0 {
        rel as isize
    } else {
        len + (rel as isize)
    };
    if k < 0 || k >= len {
        return Ok(Value::UNDEFINED);
    }
    host.get_property(this, &idx_key(k as usize))
}

fn array_push(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let mut len = get_len(host, this)?;
    for &arg in args {
        host.set_property(this, &idx_key(len), arg)?;
        len += 1;
    }
    set_len(host, this, len)?;
    Ok(Value::from_f64(len as f64))
}

fn array_pop(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    if len == 0 {
        set_len(host, this, 0)?;
        return Ok(Value::UNDEFINED);
    }
    let new_len = len - 1;
    let val = host.get_property(this, &idx_key(new_len))?;
    let vg = host.roots().pin(val);
    host.delete_property(this, &idx_key(new_len))?;
    set_len(host, this, new_len)?;
    drop(vg);
    Ok(val)
}

fn array_shift(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    if len == 0 {
        set_len(host, this, 0)?;
        return Ok(Value::UNDEFINED);
    }
    let first = host.get_property(this, &idx_key(0))?;
    let fg = host.roots().pin(first);
    for k in 1..len {
        let from_k = idx_key(k);
        let to_k = idx_key(k - 1);
        if host.has_property(this, &from_k)? {
            let v = host.get_property(this, &from_k)?;
            host.set_property(this, &to_k, v)?;
        } else {
            host.delete_property(this, &to_k)?;
        }
    }
    host.delete_property(this, &idx_key(len - 1))?;
    set_len(host, this, len - 1)?;
    drop(fg);
    Ok(first)
}

fn array_unshift(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let count = args.len();
    if count > 0 {
        for k in (0..len).rev() {
            let from_k = idx_key(k);
            let to_k = idx_key(k + count);
            if host.has_property(this, &from_k)? {
                let v = host.get_property(this, &from_k)?;
                host.set_property(this, &to_k, v)?;
            } else {
                host.delete_property(this, &to_k)?;
            }
        }
        for (j, &arg) in args.iter().enumerate() {
            host.set_property(this, &idx_key(j), arg)?;
        }
    }
    let new_len = len + count;
    set_len(host, this, new_len)?;
    Ok(Value::from_f64(new_len as f64))
}

fn array_join(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let sep = match args.first().copied() {
        Some(v) if !v.is_undefined() => to_string_units(host, v)?,
        _ => vec![u16::from(b',')],
    };
    let mut out = Vec::new();
    for i in 0..len {
        if i > 0 {
            out.extend_from_slice(&sep);
        }
        let elem = host.get_property(this, &idx_key(i))?;
        if !elem.is_undefined() && !elem.is_null() {
            out.extend(to_string_units(host, elem)?);
        }
    }
    host.alloc_string(&out)
}

fn array_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let join_fn = host.get_property(this, &key("join"))?;
    if host.is_callable(join_fn) {
        return host.call(join_fn, this, &[]);
    }
    host.intern_utf8("[object Array]")
}

fn array_slice(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let start = match args.first().copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => 0,
    };
    let end = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => len,
    };
    let count = end.saturating_sub(start);
    let out = host.alloc_array(count)?;
    let guard = host.roots().pin(out);
    for i in 0..count {
        let k = idx_key(start + i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            host.set_property(out, &idx_key(i), v)?;
        }
    }
    drop(guard);
    Ok(out)
}

fn array_concat(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let out = host.alloc_array(0)?;
    let guard = host.roots().pin(out);
    let mut n = 0usize;
    let mut items = Vec::with_capacity(1 + args.len());
    items.push(this);
    items.extend_from_slice(args);
    for item in items {
        if is_array_value(host, item) {
            let len = get_len(host, item)?;
            for i in 0..len {
                let k = idx_key(i);
                if host.has_property(item, &k)? {
                    let v = host.get_property(item, &k)?;
                    host.set_property(out, &idx_key(n), v)?;
                }
                n += 1;
            }
        } else {
            host.set_property(out, &idx_key(n), item)?;
            n += 1;
        }
    }
    set_len(host, out, n)?;
    drop(guard);
    Ok(out)
}

fn array_reverse(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let mid = len / 2;
    for lower in 0..mid {
        let upper = len - lower - 1;
        let lk = idx_key(lower);
        let uk = idx_key(upper);
        let has_l = host.has_property(this, &lk)?;
        let has_u = host.has_property(this, &uk)?;
        let lv = if has_l {
            host.get_property(this, &lk)?
        } else {
            Value::UNDEFINED
        };
        let uv = if has_u {
            host.get_property(this, &uk)?
        } else {
            Value::UNDEFINED
        };
        if has_u {
            host.set_property(this, &lk, uv)?;
        } else {
            host.delete_property(this, &lk)?;
        }
        if has_l {
            host.set_property(this, &uk, lv)?;
        } else {
            host.delete_property(this, &uk)?;
        }
    }
    Ok(this)
}

fn array_to_reversed(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let out = host.alloc_array(len)?;
    let guard = host.roots().pin(out);
    for k in 0..len {
        let v = host.get_property(this, &idx_key(len - k - 1))?;
        host.set_property(out, &idx_key(k), v)?;
    }
    drop(guard);
    Ok(out)
}

fn array_index_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    if len == 0 {
        return Ok(Value::from_i32(-1));
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let from = match args.get(1).copied() {
        Some(v) => {
            let n = to_integer_or_infinity(host, v)?;
            if n >= len as f64 {
                return Ok(Value::from_i32(-1));
            }
            if n >= 0.0 {
                n as usize
            } else {
                len.saturating_sub((-n) as usize)
            }
        }
        None => 0,
    };
    for i in from..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let elem = host.get_property(this, &k)?;
            if strict_eq_value(host, elem, search) {
                return Ok(Value::from_f64(i as f64));
            }
        }
    }
    Ok(Value::from_i32(-1))
}

fn array_last_index_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    if len == 0 {
        return Ok(Value::from_i32(-1));
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let from = match args.get(1).copied() {
        Some(v) => {
            let n = to_integer_or_infinity(host, v)?;
            if n >= 0.0 {
                (n as usize).min(len - 1)
            } else {
                let off = (-n) as usize;
                if off > len {
                    return Ok(Value::from_i32(-1));
                }
                len - off
            }
        }
        None => len - 1,
    };
    for i in (0..=from).rev() {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let elem = host.get_property(this, &k)?;
            if strict_eq_value(host, elem, search) {
                return Ok(Value::from_f64(i as f64));
            }
        }
    }
    Ok(Value::from_i32(-1))
}

fn array_includes(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    if len == 0 {
        return Ok(Value::FALSE);
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let from = match args.get(1).copied() {
        Some(v) => {
            let n = to_integer_or_infinity(host, v)?;
            if n >= len as f64 {
                return Ok(Value::FALSE);
            }
            if n >= 0.0 {
                n as usize
            } else {
                len.saturating_sub((-n) as usize)
            }
        }
        None => 0,
    };
    for i in from..len {
        let elem = host.get_property(this, &idx_key(i))?;
        if same_value_zero(host, elem, search) {
            return Ok(Value::TRUE);
        }
    }
    Ok(Value::FALSE)
}

fn strict_eq_value(host: &dyn BuiltinHost, a: Value, b: Value) -> bool {
    if let (Ok(na), Ok(nb)) = (a.as_f64(), b.as_f64()) {
        return na == nb;
    }
    if a == b {
        return true;
    }
    if crate::helpers::is_string_value(host, a) && crate::helpers::is_string_value(host, b) {
        return host.string_units(a) == host.string_units(b);
    }
    false
}

fn require_callback(host: &dyn BuiltinHost, args: &[Value]) -> Result<(Value, Value), HostError> {
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "Callback is not a function".to_string(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    Ok((cb, this_arg))
}

fn array_for_each(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
        }
    }
    Ok(Value::UNDEFINED)
}

fn array_map(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    let out = host.alloc_array(len)?;
    let guard = host.roots().pin(out);
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            let mapped = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
            host.set_property(out, &k, mapped)?;
        }
    }
    drop(guard);
    Ok(out)
}

fn array_filter(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    let out = host.alloc_array(0)?;
    let guard = host.roots().pin(out);
    let mut to = 0usize;
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            let vg = host.roots().pin(v);
            let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
            if host.to_boolean(res) {
                host.set_property(out, &idx_key(to), v)?;
                to += 1;
            }
            drop(vg);
        }
    }
    drop(guard);
    Ok(out)
}

fn array_every(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
            if !host.to_boolean(res) {
                return Ok(Value::FALSE);
            }
        }
    }
    Ok(Value::TRUE)
}

fn array_some(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
            if host.to_boolean(res) {
                return Ok(Value::TRUE);
            }
        }
    }
    Ok(Value::FALSE)
}

fn array_find(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in 0..len {
        let v = host.get_property(this, &idx_key(i))?;
        let vg = host.roots().pin(v);
        let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
        if host.to_boolean(res) {
            drop(vg);
            return Ok(v);
        }
        drop(vg);
    }
    Ok(Value::UNDEFINED)
}

fn array_find_index(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in 0..len {
        let v = host.get_property(this, &idx_key(i))?;
        let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
        if host.to_boolean(res) {
            return Ok(Value::from_f64(i as f64));
        }
    }
    Ok(Value::from_i32(-1))
}

fn array_find_last(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in (0..len).rev() {
        let v = host.get_property(this, &idx_key(i))?;
        let vg = host.roots().pin(v);
        let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
        if host.to_boolean(res) {
            drop(vg);
            return Ok(v);
        }
        drop(vg);
    }
    Ok(Value::UNDEFINED)
}

fn array_find_last_index(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    for i in (0..len).rev() {
        let v = host.get_property(this, &idx_key(i))?;
        let res = host.call(cb, this_arg, &[v, Value::from_f64(i as f64), this])?;
        if host.to_boolean(res) {
            return Ok(Value::from_f64(i as f64));
        }
    }
    Ok(Value::from_i32(-1))
}

fn array_reduce(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "Reduce callback is not a function".to_string(),
        ));
    }
    let mut k = 0usize;
    let mut acc = if args.len() >= 2 {
        args[1]
    } else {
        let mut found = None;
        while k < len {
            let key = idx_key(k);
            if host.has_property(this, &key)? {
                found = Some(host.get_property(this, &key)?);
                k += 1;
                break;
            }
            k += 1;
        }
        found.ok_or_else(|| {
            HostError::TypeError("Reduce of empty array with no initial value".to_string())
        })?
    };
    while k < len {
        let key = idx_key(k);
        if host.has_property(this, &key)? {
            let v = host.get_property(this, &key)?;
            let ag = host.roots().pin(acc);
            acc = host.call(
                cb,
                Value::UNDEFINED,
                &[acc, v, Value::from_f64(k as f64), this],
            )?;
            drop(ag);
        }
        k += 1;
    }
    Ok(acc)
}

fn array_reduce_right(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "ReduceRight callback is not a function".to_string(),
        ));
    }
    let mut k = len as isize - 1;
    let mut acc = if args.len() >= 2 {
        args[1]
    } else {
        let mut found = None;
        while k >= 0 {
            let key = idx_key(k as usize);
            if host.has_property(this, &key)? {
                found = Some(host.get_property(this, &key)?);
                k -= 1;
                break;
            }
            k -= 1;
        }
        found.ok_or_else(|| {
            HostError::TypeError("Reduce of empty array with no initial value".to_string())
        })?
    };
    while k >= 0 {
        let key = idx_key(k as usize);
        if host.has_property(this, &key)? {
            let v = host.get_property(this, &key)?;
            let ag = host.roots().pin(acc);
            acc = host.call(
                cb,
                Value::UNDEFINED,
                &[acc, v, Value::from_f64(k as f64), this],
            )?;
            drop(ag);
        }
        k -= 1;
    }
    Ok(acc)
}

fn array_fill(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let value = args.first().copied().unwrap_or(Value::UNDEFINED);
    let start = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => 0,
    };
    let end = match args.get(2).copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => len,
    };
    for i in start..end {
        host.set_property(this, &idx_key(i), value)?;
    }
    Ok(this)
}

fn array_copy_within(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let to = resolve_index(
        to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?,
        len,
    );
    let from = resolve_index(
        to_integer_or_infinity(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?,
        len,
    );
    let end = match args.get(2).copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => len,
    };
    let count = end.saturating_sub(from).min(len.saturating_sub(to));
    let mut vals = Vec::with_capacity(count);
    for i in 0..count {
        let k = idx_key(from + i);
        let present = host.has_property(this, &k)?;
        let v = if present {
            Some(host.get_property(this, &k)?)
        } else {
            None
        };
        vals.push(v);
    }
    for (i, v) in vals.into_iter().enumerate() {
        let k = idx_key(to + i);
        match v {
            Some(val) => {
                host.set_property(this, &k, val)?;
            }
            None => {
                host.delete_property(this, &k)?;
            }
        }
    }
    Ok(this)
}

fn flatten_into(
    host: &mut dyn BuiltinHost,
    target: Value,
    source: Value,
    source_len: usize,
    start: usize,
    depth: usize,
) -> Result<usize, HostError> {
    let mut target_idx = start;
    for i in 0..source_len {
        let k = idx_key(i);
        if host.has_property(source, &k)? {
            let elem = host.get_property(source, &k)?;
            let eg = host.roots().pin(elem);
            if depth > 0 && is_array_value(host, elem) {
                let sub_len = get_len(host, elem)?;
                target_idx = flatten_into(host, target, elem, sub_len, target_idx, depth - 1)?;
            } else {
                host.set_property(target, &idx_key(target_idx), elem)?;
                target_idx += 1;
            }
            drop(eg);
        }
    }
    Ok(target_idx)
}

fn array_flat(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let depth = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            let d = to_integer_or_infinity(host, v)?;
            if d <= 0.0 {
                0
            } else if d.is_infinite() {
                usize::MAX
            } else {
                d as usize
            }
        }
        _ => 1,
    };
    let out = host.alloc_array(0)?;
    let guard = host.roots().pin(out);
    let final_len = flatten_into(host, out, this, len, 0, depth)?;
    set_len(host, out, final_len)?;
    drop(guard);
    Ok(out)
}

fn array_flat_map(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let (cb, this_arg) = require_callback(host, args)?;
    let out = host.alloc_array(0)?;
    let guard = host.roots().pin(out);
    let mut target_idx = 0usize;
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let elem = host.get_property(this, &k)?;
            let mapped = host.call(cb, this_arg, &[elem, Value::from_f64(i as f64), this])?;
            let mg = host.roots().pin(mapped);
            if is_array_value(host, mapped) {
                let sub_len = get_len(host, mapped)?;
                target_idx = flatten_into(host, out, mapped, sub_len, target_idx, 0)?;
            } else {
                host.set_property(out, &idx_key(target_idx), mapped)?;
                target_idx += 1;
            }
            drop(mg);
        }
    }
    set_len(host, out, target_idx)?;
    drop(guard);
    Ok(out)
}

fn compare_sort_items(
    host: &mut dyn BuiltinHost,
    a: Value,
    b: Value,
    cmp: Option<Value>,
) -> Result<Ordering, HostError> {
    if a.is_undefined() && b.is_undefined() {
        return Ok(Ordering::Equal);
    }
    if a.is_undefined() {
        return Ok(Ordering::Greater);
    }
    if b.is_undefined() {
        return Ok(Ordering::Less);
    }
    if let Some(cb) = cmp {
        let res = host.call(cb, Value::UNDEFINED, &[a, b])?;
        let n = host.to_number(res)?;
        if n < 0.0 {
            return Ok(Ordering::Less);
        }
        if n > 0.0 {
            return Ok(Ordering::Greater);
        }
        return Ok(Ordering::Equal);
    }
    let sa = to_string_units(host, a)?;
    let sb = to_string_units(host, b)?;
    Ok(sa.cmp(&sb))
}

fn merge_sort_values(
    host: &mut dyn BuiltinHost,
    items: &mut [Value],
    cmp: Option<Value>,
) -> Result<(), HostError> {
    let n = items.len();
    if n <= 1 {
        return Ok(());
    }
    let mid = n / 2;
    merge_sort_values(host, &mut items[..mid], cmp)?;
    merge_sort_values(host, &mut items[mid..], cmp)?;
    let mut merged = Vec::with_capacity(n);
    let (left, right) = items.split_at(mid);
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        // <= mantém a ordenação estável!
        if compare_sort_items(host, left[i], right[j], cmp)? != Ordering::Greater {
            merged.push(left[i]);
            i += 1;
        } else {
            merged.push(right[j]);
            j += 1;
        }
    }
    merged.extend_from_slice(&left[i..]);
    merged.extend_from_slice(&right[j..]);
    items.copy_from_slice(&merged);
    Ok(())
}

fn array_sort(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let cmp = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            if !host.is_callable(v) {
                return Err(HostError::TypeError(
                    "The comparison function must be a function".to_string(),
                ));
            }
            Some(v)
        }
        _ => None,
    };
    let len = get_len(host, this)?;
    let mut items = Vec::new();
    let mut guards = Vec::new();
    for i in 0..len {
        let k = idx_key(i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            guards.push(host.roots().pin(v));
            items.push(v);
        }
    }
    merge_sort_values(host, &mut items, cmp)?;
    for (i, &val) in items.iter().enumerate() {
        host.set_property(this, &idx_key(i), val)?;
    }
    for i in items.len()..len {
        host.delete_property(this, &idx_key(i))?;
    }
    drop(guards);
    Ok(this)
}

fn array_to_sorted(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let cmp = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            if !host.is_callable(v) {
                return Err(HostError::TypeError(
                    "The comparison function must be a function".to_string(),
                ));
            }
            Some(v)
        }
        _ => None,
    };
    let len = get_len(host, this)?;
    let mut items = Vec::with_capacity(len);
    let mut guards = Vec::with_capacity(len);
    for i in 0..len {
        let v = host.get_property(this, &idx_key(i))?;
        guards.push(host.roots().pin(v));
        items.push(v);
    }
    merge_sort_values(host, &mut items, cmp)?;
    let out = host.alloc_array(len)?;
    let og = host.roots().pin(out);
    for (i, &val) in items.iter().enumerate() {
        host.set_property(out, &idx_key(i), val)?;
    }
    drop(og);
    drop(guards);
    Ok(out)
}

fn array_splice(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let start = match args.first().copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => 0,
    };
    let del_count = if args.is_empty() {
        0
    } else if args.len() == 1 {
        len - start
    } else {
        (to_integer_or_infinity(host, args[1])?.max(0.0) as usize).min(len - start)
    };
    let removed = host.alloc_array(del_count)?;
    let rg = host.roots().pin(removed);
    for i in 0..del_count {
        let k = idx_key(start + i);
        if host.has_property(this, &k)? {
            let v = host.get_property(this, &k)?;
            host.set_property(removed, &idx_key(i), v)?;
        }
    }
    let items = if args.len() > 2 { &args[2..] } else { &[] };
    let mut tail = Vec::new();
    for i in (start + del_count)..len {
        let k = idx_key(i);
        let v = if host.has_property(this, &k)? {
            Some(host.get_property(this, &k)?)
        } else {
            None
        };
        tail.push(v);
    }
    for (i, &item) in items.iter().enumerate() {
        host.set_property(this, &idx_key(start + i), item)?;
    }
    for (i, v) in tail.into_iter().enumerate() {
        let k = idx_key(start + items.len() + i);
        match v {
            Some(val) => {
                host.set_property(this, &k, val)?;
            }
            None => {
                host.delete_property(this, &k)?;
            }
        }
    }
    let new_len = len - del_count + items.len();
    for i in new_len..len {
        host.delete_property(this, &idx_key(i))?;
    }
    set_len(host, this, new_len)?;
    drop(rg);
    Ok(removed)
}

fn array_to_spliced(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let start = match args.first().copied() {
        Some(v) if !v.is_undefined() => resolve_index(to_integer_or_infinity(host, v)?, len),
        _ => 0,
    };
    let del_count = if args.is_empty() {
        0
    } else if args.len() == 1 {
        len - start
    } else {
        (to_integer_or_infinity(host, args[1])?.max(0.0) as usize).min(len - start)
    };
    let items = if args.len() > 2 { &args[2..] } else { &[] };
    let new_len = len - del_count + items.len();
    let out = host.alloc_array(new_len)?;
    let og = host.roots().pin(out);
    for i in 0..start {
        let v = host.get_property(this, &idx_key(i))?;
        host.set_property(out, &idx_key(i), v)?;
    }
    for (i, &item) in items.iter().enumerate() {
        host.set_property(out, &idx_key(start + i), item)?;
    }
    for i in (start + del_count)..len {
        let v = host.get_property(this, &idx_key(i))?;
        host.set_property(out, &idx_key(i - del_count + items.len()), v)?;
    }
    drop(og);
    Ok(out)
}

fn array_with(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    require_object_coercible(this)?;
    let len = get_len(host, this)?;
    let rel = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let actual = if rel >= 0.0 {
        rel as isize
    } else {
        len as isize + (rel as isize)
    };
    if actual < 0 || actual >= len as isize {
        return Err(HostError::RangeError(
            "Invalid index for Array.prototype.with".to_string(),
        ));
    }
    let val = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let out = host.alloc_array(len)?;
    let og = host.roots().pin(out);
    for i in 0..len {
        let v = if i == actual as usize {
            val
        } else {
            host.get_property(this, &idx_key(i))?
        };
        host.set_property(out, &idx_key(i), v)?;
    }
    drop(og);
    Ok(out)
}
