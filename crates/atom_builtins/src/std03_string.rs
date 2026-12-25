use atom_objects::{BuiltinHost, HostError, PropertyKey};
use atom_value::Value;

use crate::helpers::{
    require_object_coercible, set_ctor_prop, set_fn, to_integer_or_infinity, to_string_units,
    to_uint32,
};

pub fn install_string(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let str_proto = host.intrinsics().string_proto;

    set_fn(host, str_proto, "charAt", 1, string_char_at)?;
    set_fn(host, str_proto, "charCodeAt", 1, string_char_code_at)?;
    set_fn(host, str_proto, "codePointAt", 1, string_code_point_at)?;
    set_fn(host, str_proto, "at", 1, string_at)?;
    set_fn(host, str_proto, "concat", 1, string_concat)?;
    set_fn(host, str_proto, "endsWith", 1, string_ends_with)?;
    set_fn(host, str_proto, "includes", 1, string_includes)?;
    set_fn(host, str_proto, "indexOf", 1, string_index_of)?;
    set_fn(host, str_proto, "lastIndexOf", 1, string_last_index_of)?;
    set_fn(host, str_proto, "padEnd", 1, string_pad_end)?;
    set_fn(host, str_proto, "padStart", 1, string_pad_start)?;
    set_fn(host, str_proto, "repeat", 1, string_repeat)?;
    set_fn(host, str_proto, "replace", 2, string_replace)?;
    set_fn(host, str_proto, "replaceAll", 2, string_replace_all)?;
    set_fn(host, str_proto, "slice", 2, string_slice)?;
    set_fn(host, str_proto, "split", 2, string_split)?;
    set_fn(host, str_proto, "startsWith", 1, string_starts_with)?;
    set_fn(host, str_proto, "substring", 2, string_substring)?;
    set_fn(host, str_proto, "substr", 2, string_substr)?;
    set_fn(host, str_proto, "toLowerCase", 0, string_to_lower_case)?;
    set_fn(host, str_proto, "toUpperCase", 0, string_to_upper_case)?;
    set_fn(host, str_proto, "trim", 0, string_trim)?;
    set_fn(host, str_proto, "trimStart", 0, string_trim_start)?;
    set_fn(host, str_proto, "trimEnd", 0, string_trim_end)?;
    set_fn(host, str_proto, "isWellFormed", 0, string_is_well_formed)?;
    set_fn(host, str_proto, "toWellFormed", 0, string_to_well_formed)?;
    set_fn(host, str_proto, "toString", 0, string_to_string)?;
    set_fn(host, str_proto, "valueOf", 0, string_value_of)?;

    let ctor = set_ctor_prop(host, global, "String", 1, string_ctor, str_proto)?;
    let guard = host.roots().pin(ctor);
    set_fn(host, ctor, "fromCharCode", 1, string_from_char_code)?;
    set_fn(host, ctor, "fromCodePoint", 1, string_from_code_point)?;
    set_fn(host, ctor, "raw", 1, string_raw)?;
    drop(guard);
    Ok(())
}

fn this_units(host: &mut dyn BuiltinHost, this: Value) -> Result<Vec<u16>, HostError> {
    require_object_coercible(this)?;
    to_string_units(host, this)
}

fn string_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    if args.is_empty() {
        return host.intern_utf8("");
    }
    host.to_string(args[0])
}

fn string_from_char_code(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut units = Vec::with_capacity(args.len());
    for &arg in args {
        let code = to_uint32(host, arg)? as u16;
        units.push(code);
    }
    host.alloc_string(&units)
}

fn string_from_code_point(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut units = Vec::with_capacity(args.len());
    for &arg in args {
        let n = host.to_number(arg)?;
        if !n.is_finite() || n.trunc() != n || !(0.0..=1_114_111.0).contains(&n) {
            return Err(HostError::RangeError(format!("Invalid code point {n}")));
        }
        let cp = n as u32;
        if cp <= 0xFFFF {
            units.push(cp as u16);
        } else {
            let offset = cp - 0x1_0000;
            units.push(0xD800 + ((offset >> 10) as u16));
            units.push(0xDC00 + ((offset & 0x3FF) as u16));
        }
    }
    host.alloc_string(&units)
}

fn string_raw(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let template = args.first().copied().unwrap_or(Value::UNDEFINED);
    require_object_coercible(template)?;
    let raw = host.get_property(template, &PropertyKey::from_utf8("raw"))?;
    require_object_coercible(raw)?;
    let len_val = host.get_property(raw, &PropertyKey::from_utf8("length"))?;
    let len = crate::helpers::to_length(host, len_val)?;
    if len == 0 {
        return host.intern_utf8("");
    }
    let mut out = Vec::new();
    for i in 0..len {
        let seg = host.get_property(raw, &PropertyKey::from_utf8(&i.to_string()))?;
        out.extend(to_string_units(host, seg)?);
        if i + 1 < len {
            if let Some(&sub) = args.get(i + 1) {
                out.extend(to_string_units(host, sub)?);
            }
        }
    }
    host.alloc_string(&out)
}

fn string_char_at(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let pos = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if pos < 0.0 || pos >= units.len() as f64 {
        return host.intern_utf8("");
    }
    host.alloc_string(&[units[pos as usize]])
}

fn string_char_code_at(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let pos = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if pos < 0.0 || pos >= units.len() as f64 {
        return Ok(Value::from_f64(f64::NAN));
    }
    Ok(Value::from_i32(i32::from(units[pos as usize])))
}

fn string_code_point_at(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let pos = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if pos < 0.0 || pos >= units.len() as f64 {
        return Ok(Value::UNDEFINED);
    }
    let idx = pos as usize;
    let first = units[idx];
    if (0xD800..=0xDBFF).contains(&first) && idx + 1 < units.len() {
        let second = units[idx + 1];
        if (0xDC00..=0xDFFF).contains(&second) {
            let cp =
                0x1_0000 + (((u32::from(first) - 0xD800) << 10) | (u32::from(second) - 0xDC00));
            return Ok(Value::from_f64(f64::from(cp)));
        }
    }
    Ok(Value::from_i32(i32::from(first)))
}

fn string_at(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let len = units.len() as isize;
    let rel = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let k = if rel >= 0.0 {
        rel as isize
    } else {
        len + (rel as isize)
    };
    if k < 0 || k >= len {
        return Ok(Value::UNDEFINED);
    }
    host.alloc_string(&[units[k as usize]])
}

fn string_concat(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut out = this_units(host, this)?;
    for &arg in args {
        out.extend(to_string_units(host, arg)?);
    }
    host.alloc_string(&out)
}

fn find_subslice(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(haystack.len()));
    }
    if from + needle.len() > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}

fn string_index_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let pos = match args.get(1).copied() {
        Some(v) => to_integer_or_infinity(host, v)?.max(0.0) as usize,
        None => 0,
    }
    .min(units.len());
    let res = find_subslice(&units, &search, pos)
        .map(|p| p as i32)
        .unwrap_or(-1);
    Ok(Value::from_i32(res))
}

fn string_last_index_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let num_pos = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => host.to_number(v)?,
        _ => f64::NAN,
    };
    let pos = if num_pos.is_nan() {
        units.len()
    } else {
        num_pos.trunc().max(0.0).min(units.len() as f64) as usize
    };
    if search.is_empty() {
        return Ok(Value::from_f64(pos as f64));
    }
    let max_start = pos.min(units.len().saturating_sub(search.len()));
    for i in (0..=max_start).rev() {
        if units.get(i..i + search.len()) == Some(search.as_slice()) {
            return Ok(Value::from_f64(i as f64));
        }
    }
    Ok(Value::from_i32(-1))
}

fn string_includes(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let pos = match args.get(1).copied() {
        Some(v) => to_integer_or_infinity(host, v)?.max(0.0) as usize,
        None => 0,
    }
    .min(units.len());
    Ok(Value::from_bool(
        find_subslice(&units, &search, pos).is_some(),
    ))
}

fn string_starts_with(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let pos = match args.get(1).copied() {
        Some(v) => to_integer_or_infinity(host, v)?.max(0.0) as usize,
        None => 0,
    }
    .min(units.len());
    let ok = units.get(pos..pos + search.len()) == Some(search.as_slice());
    Ok(Value::from_bool(ok))
}

fn string_ends_with(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let end = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => {
            (to_integer_or_infinity(host, v)?.max(0.0) as usize).min(units.len())
        }
        _ => units.len(),
    };
    if search.len() > end {
        return Ok(Value::FALSE);
    }
    Ok(Value::from_bool(
        units[end - search.len()..end] == search[..],
    ))
}

fn resolve_slice_idx(rel: f64, len: usize) -> usize {
    if rel < 0.0 {
        let off = (-rel).min(len as f64) as usize;
        len - off
    } else {
        (rel as usize).min(len)
    }
}

fn string_slice(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let len = units.len();
    let start = match args.first().copied() {
        Some(v) if !v.is_undefined() => resolve_slice_idx(to_integer_or_infinity(host, v)?, len),
        _ => 0,
    };
    let end = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => resolve_slice_idx(to_integer_or_infinity(host, v)?, len),
        _ => len,
    };
    if start >= end {
        return host.intern_utf8("");
    }
    host.alloc_string(&units[start..end])
}

fn string_substring(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let len = units.len();
    let a = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            (to_integer_or_infinity(host, v)?.max(0.0) as usize).min(len)
        }
        _ => 0,
    };
    let b = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => {
            (to_integer_or_infinity(host, v)?.max(0.0) as usize).min(len)
        }
        _ => len,
    };
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    host.alloc_string(&units[start..end])
}

fn string_substr(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let len = units.len();
    let start = match args.first().copied() {
        Some(v) if !v.is_undefined() => resolve_slice_idx(to_integer_or_infinity(host, v)?, len),
        _ => 0,
    };
    let count = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => to_integer_or_infinity(host, v)?.max(0.0) as usize,
        _ => len,
    };
    let end = start.saturating_add(count).min(len);
    host.alloc_string(&units[start..end])
}

fn string_split(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let sep_val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let limit = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => to_uint32(host, v)? as usize,
        _ => usize::MAX,
    };
    if limit == 0 {
        return host.alloc_array(0);
    }
    if sep_val.is_undefined() {
        let arr = host.alloc_array(1)?;
        let ag = host.roots().pin(arr);
        let s = host.alloc_string(&units)?;
        host.set_property(arr, &PropertyKey::from_utf8("0"), s)?;
        drop(ag);
        return Ok(arr);
    }
    let sep = to_string_units(host, sep_val)?;
    let mut parts: Vec<Vec<u16>> = Vec::new();
    if sep.is_empty() {
        for &u in units.iter().take(limit) {
            parts.push(vec![u]);
        }
    } else {
        let mut start = 0;
        while parts.len() < limit {
            if let Some(pos) = find_subslice(&units, &sep, start) {
                parts.push(units[start..pos].to_vec());
                start = pos + sep.len();
            } else {
                parts.push(units[start..].to_vec());
                break;
            }
        }
    }
    let arr = host.alloc_array(parts.len())?;
    let ag = host.roots().pin(arr);
    for (i, part) in parts.into_iter().enumerate() {
        let s = host.alloc_string(&part)?;
        let sg = host.roots().pin(s);
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), s)?;
        drop(sg);
    }
    drop(ag);
    Ok(arr)
}

fn string_replace(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let repl_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let Some(pos) = find_subslice(&units, &search, 0) else {
        return host.alloc_string(&units);
    };
    let repl = if host.is_callable(repl_arg) {
        let matched = host.alloc_string(&search)?;
        let full = host.alloc_string(&units)?;
        let res = host.call(
            repl_arg,
            Value::UNDEFINED,
            &[matched, Value::from_f64(pos as f64), full],
        )?;
        to_string_units(host, res)?
    } else {
        to_string_units(host, repl_arg)?
    };
    let mut out = Vec::with_capacity(units.len() - search.len() + repl.len());
    out.extend_from_slice(&units[..pos]);
    out.extend_from_slice(&repl);
    out.extend_from_slice(&units[pos + search.len()..]);
    host.alloc_string(&out)
}

fn string_replace_all(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let search = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let repl_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let is_fn = host.is_callable(repl_arg);
    let repl_static = if is_fn {
        Vec::new()
    } else {
        to_string_units(host, repl_arg)?
    };
    let mut out = Vec::new();
    let mut pos = 0;
    let step = search.len().max(1);
    while pos <= units.len() {
        if search.is_empty() {
            let r = if is_fn {
                let empty = host.intern_utf8("")?;
                let full = host.alloc_string(&units)?;
                let res = host.call(
                    repl_arg,
                    Value::UNDEFINED,
                    &[empty, Value::from_f64(pos as f64), full],
                )?;
                to_string_units(host, res)?
            } else {
                repl_static.clone()
            };
            out.extend_from_slice(&r);
            if pos == units.len() {
                break;
            }
            out.push(units[pos]);
            pos += 1;
        } else if let Some(found) = find_subslice(&units, &search, pos) {
            out.extend_from_slice(&units[pos..found]);
            let r = if is_fn {
                let m = host.alloc_string(&search)?;
                let full = host.alloc_string(&units)?;
                let res = host.call(
                    repl_arg,
                    Value::UNDEFINED,
                    &[m, Value::from_f64(found as f64), full],
                )?;
                to_string_units(host, res)?
            } else {
                repl_static.clone()
            };
            out.extend_from_slice(&r);
            pos = found + step;
        } else {
            out.extend_from_slice(&units[pos..]);
            break;
        }
    }
    host.alloc_string(&out)
}

fn string_repeat(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let count = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if count < 0.0 || count.is_infinite() {
        return Err(HostError::RangeError("Invalid count value".to_string()));
    }
    let n = count as usize;
    let mut out = Vec::with_capacity(units.len().saturating_mul(n));
    for _ in 0..n {
        out.extend_from_slice(&units);
    }
    host.alloc_string(&out)
}

fn pad_impl(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
    start: bool,
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let target_len =
        crate::helpers::to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if target_len <= units.len() {
        return host.alloc_string(&units);
    }
    let fill = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => to_string_units(host, v)?,
        _ => vec![u16::from(b' ')],
    };
    if fill.is_empty() {
        return host.alloc_string(&units);
    }
    let pad_len = target_len - units.len();
    let mut pad = Vec::with_capacity(pad_len);
    while pad.len() < pad_len {
        let rem = pad_len - pad.len();
        pad.extend_from_slice(&fill[..fill.len().min(rem)]);
    }
    let mut out = Vec::with_capacity(target_len);
    if start {
        out.extend_from_slice(&pad);
        out.extend_from_slice(&units);
    } else {
        out.extend_from_slice(&units);
        out.extend_from_slice(&pad);
    }
    host.alloc_string(&out)
}

fn string_pad_start(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    pad_impl(host, this, args, true)
}

fn string_pad_end(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    pad_impl(host, this, args, false)
}

fn is_es_whitespace(u: u16) -> bool {
    matches!(
        u,
        0x0009..=0x000D | 0x0020 | 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

fn string_trim(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let start = units
        .iter()
        .position(|&u| !is_es_whitespace(u))
        .unwrap_or(units.len());
    let end = units
        .iter()
        .rposition(|&u| !is_es_whitespace(u))
        .map_or(start, |p| p + 1);
    host.alloc_string(&units[start..end])
}

fn string_trim_start(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let start = units
        .iter()
        .position(|&u| !is_es_whitespace(u))
        .unwrap_or(units.len());
    host.alloc_string(&units[start..])
}

fn string_trim_end(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let end = units
        .iter()
        .rposition(|&u| !is_es_whitespace(u))
        .map_or(0, |p| p + 1);
    host.alloc_string(&units[..end])
}

fn string_to_lower_case(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let mut out = Vec::with_capacity(units.len());
    for item in std::char::decode_utf16(units) {
        match item {
            Ok(ch) => {
                for lower in ch.to_lowercase() {
                    let mut buf = [0u16; 2];
                    out.extend_from_slice(lower.encode_utf16(&mut buf));
                }
            }
            Err(err) => out.push(err.unpaired_surrogate()),
        }
    }
    host.alloc_string(&out)
}

fn string_to_upper_case(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let mut out = Vec::with_capacity(units.len());
    for item in std::char::decode_utf16(units) {
        match item {
            Ok(ch) => {
                for upper in ch.to_uppercase() {
                    let mut buf = [0u16; 2];
                    out.extend_from_slice(upper.encode_utf16(&mut buf));
                }
            }
            Err(err) => out.push(err.unpaired_surrogate()),
        }
    }
    host.alloc_string(&out)
}

fn string_is_well_formed(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let ok = std::char::decode_utf16(units).all(|r| r.is_ok());
    Ok(Value::from_bool(ok))
}

fn string_to_well_formed(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let units = this_units(host, this)?;
    let mut out = Vec::with_capacity(units.len());
    for item in std::char::decode_utf16(units) {
        match item {
            Ok(ch) => {
                let mut buf = [0u16; 2];
                out.extend_from_slice(ch.encode_utf16(&mut buf));
            }
            Err(_) => out.push(0xFFFD),
        }
    }
    host.alloc_string(&out)
}

fn string_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if crate::helpers::is_string_value(host, this) {
        return Ok(this);
    }
    Err(HostError::TypeError(
        "String.prototype.toString requires a string".to_string(),
    ))
}

fn string_value_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    string_to_string(host, this, &[])
}
