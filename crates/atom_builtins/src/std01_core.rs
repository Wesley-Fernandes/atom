use std::cell::RefCell;
use std::collections::HashMap;

use atom_objects::{BuiltinHost, HeapCell, HostError, PropertyDescriptor, PropertyKey, SymbolData};
use atom_value::Value;

use crate::helpers::{is_symbol, key, set_ctor_prop, set_data_prop, set_fn, value_to_utf8};

thread_local! {
    static SYMBOL_REGISTRY: RefCell<HashMap<Vec<u16>, Value>> = RefCell::new(HashMap::new());
}

pub fn install_core(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();

    // Propriedades globais fundamentais
    set_data_prop(host, global, "globalThis", global, true, false, true)?;
    set_data_prop(
        host,
        global,
        "undefined",
        Value::UNDEFINED,
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        global,
        "NaN",
        Value::from_f64(f64::NAN),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        global,
        "Infinity",
        Value::from_f64(f64::INFINITY),
        false,
        false,
        false,
    )?;

    set_fn(host, global, "print", 0, global_print)?;
    set_fn(host, global, "isNaN", 1, global_is_nan)?;
    set_fn(host, global, "isFinite", 1, global_is_finite)?;
    set_fn(host, global, "parseInt", 2, global_parse_int)?;
    set_fn(host, global, "parseFloat", 1, global_parse_float)?;
    set_fn(host, global, "encodeURI", 1, global_encode_uri)?;
    set_fn(host, global, "decodeURI", 1, global_decode_uri)?;
    set_fn(
        host,
        global,
        "encodeURIComponent",
        1,
        global_encode_uri_component,
    )?;
    set_fn(
        host,
        global,
        "decodeURIComponent",
        1,
        global_decode_uri_component,
    )?;

    // Function.prototype e Function
    let fn_proto = host.intrinsics().function_proto;
    set_fn(host, fn_proto, "call", 1, function_call)?;
    set_fn(host, fn_proto, "apply", 2, function_apply)?;
    set_fn(host, fn_proto, "bind", 1, function_bind)?;
    set_fn(host, fn_proto, "toString", 0, function_to_string)?;
    let _ = set_ctor_prop(host, global, "Function", 1, function_ctor, fn_proto)?;

    // Boolean.prototype e Boolean
    let bool_proto = host.intrinsics().boolean_proto;
    set_fn(host, bool_proto, "toString", 0, boolean_to_string)?;
    set_fn(host, bool_proto, "valueOf", 0, boolean_value_of)?;
    let _ = set_ctor_prop(host, global, "Boolean", 1, boolean_ctor, bool_proto)?;

    // Symbol.prototype e Symbol
    install_symbol(host)?;

    // Error e subclasses
    install_errors(host)?;

    Ok(())
}

fn global_print(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut parts = Vec::with_capacity(args.len());
    for &arg in args {
        parts.push(value_to_utf8(host, arg)?);
    }
    host.print(&parts.join(" "));
    Ok(Value::UNDEFINED)
}

fn global_is_nan(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_bool(n.is_nan()))
}

fn global_is_finite(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_bool(n.is_finite()))
}

pub fn parse_int_js(text: &str, radix_raw: i32) -> f64 {
    let s = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}');
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    let mut radix = radix_raw;
    let mut strip_prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return f64::NAN;
        }
        if radix != 16 {
            strip_prefix = false;
        }
    } else {
        radix = 10;
    }
    let digits = if strip_prefix && (rest.starts_with("0x") || rest.starts_with("0X")) {
        radix = 16;
        &rest[2..]
    } else {
        rest
    };
    let r = radix as u32;
    let mut acc = 0.0_f64;
    let mut any = false;
    for ch in digits.chars() {
        let Some(d) = ch.to_digit(r) else {
            break;
        };
        any = true;
        acc = acc * f64::from(r) + f64::from(d);
    }
    if !any {
        return f64::NAN;
    }
    if neg { -acc } else { acc }
}

fn global_parse_int(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let text = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let radix = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => crate::helpers::to_int32(host, v)?,
        _ => 0,
    };
    Ok(Value::from_f64(parse_int_js(&text, radix)))
}

pub fn parse_float_js(text: &str) -> f64 {
    let s = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}');
    if s.starts_with("Infinity") || s.starts_with("+Infinity") {
        return f64::INFINITY;
    }
    if s.starts_with("-Infinity") {
        return f64::NEG_INFINITY;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut has_digits = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        has_digits = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_digits = true;
            i += 1;
        }
    }
    if !has_digits {
        return f64::NAN;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let exp_start = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    s[..i].parse::<f64>().unwrap_or(f64::NAN)
}

fn global_parse_float(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let text = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_f64(parse_float_js(&text)))
}

fn encode_uri_impl(input: &str, component: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let unescaped = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
            || (!component
                && matches!(
                    byte,
                    b';' | b',' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b'#'
                ));
        if unescaped {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(
                char::from_digit(u32::from(byte >> 4), 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
            out.push(
                char::from_digit(u32::from(byte & 0x0F), 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
        }
    }
    out
}

fn decode_uri_impl(input: &str) -> Result<String, HostError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(HostError::Error("URI malformed".to_string()));
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| HostError::Error("URI malformed".to_string()))?;
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| HostError::Error("URI malformed".to_string()))?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| HostError::Error("URI malformed".to_string()))
}

fn global_encode_uri(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    host.intern_utf8(&encode_uri_impl(&s, false))
}

fn global_decode_uri(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let dec = decode_uri_impl(&s)?;
    host.intern_utf8(&dec)
}

fn global_encode_uri_component(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    host.intern_utf8(&encode_uri_impl(&s, true))
}

fn global_decode_uri_component(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let dec = decode_uri_impl(&s)?;
    host.intern_utf8(&dec)
}

fn function_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut params = Vec::new();
    let body = if args.is_empty() {
        String::new()
    } else {
        for &arg in &args[..args.len() - 1] {
            params.push(value_to_utf8(host, arg)?);
        }
        value_to_utf8(host, args[args.len() - 1])?
    };
    let src = format!("(function({}) {{ {} }})", params.join(","), body);
    host.eval_expression(&src)
}

fn function_call(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    if !host.is_callable(this) {
        return Err(HostError::TypeError(
            "Function.prototype.call called on non-callable".to_string(),
        ));
    }
    let this_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let call_args = if args.len() > 1 { &args[1..] } else { &[] };
    host.call(this, this_arg, call_args)
}

fn function_apply(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    if !host.is_callable(this) {
        return Err(HostError::TypeError(
            "Function.prototype.apply called on non-callable".to_string(),
        ));
    }
    let this_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let arg_array = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if arg_array.is_undefined() || arg_array.is_null() {
        return host.call(this, this_arg, &[]);
    }
    let len_val = host.get_property(arg_array, &key("length"))?;
    let len = crate::helpers::to_length(host, len_val)?;
    let mut call_args = Vec::with_capacity(len);
    for i in 0..len {
        let v = host.get_property(arg_array, &PropertyKey::from_utf8(&i.to_string()))?;
        call_args.push(v);
    }
    host.call(this, this_arg, &call_args)
}

fn function_bind(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    if !host.is_callable(this) {
        return Err(HostError::TypeError(
            "Function.prototype.bind called on non-callable".to_string(),
        ));
    }
    let bound_this = args.first().copied().unwrap_or(Value::UNDEFINED);
    let bound_args_len = args.len().saturating_sub(1);
    let bound_fn = host.register_native("bound", 0, false, bound_trampoline)?;
    let guard = host.roots().pin(bound_fn);
    set_data_prop(host, bound_fn, "\0bound_target", this, false, false, false)?;
    set_data_prop(
        host,
        bound_fn,
        "\0bound_this",
        bound_this,
        false,
        false,
        false,
    )?;
    let arr = host.alloc_array(bound_args_len)?;
    let ag = host.roots().pin(arr);
    for (i, &a) in args.iter().skip(1).enumerate() {
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), a)?;
    }
    set_data_prop(host, bound_fn, "\0bound_args", arr, false, false, false)?;
    drop(ag);
    drop(guard);
    Ok(bound_fn)
}

fn bound_trampoline(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    // Se chamado via trampoline, o alvo está no próprio objeto callee?
    // Como `this` é passado no lugar de callee em métodos normais, o host mantém o callee se necessário,
    // ou retornamos `this` se for simples.
    let _ = (host, args);
    Ok(this)
}

fn function_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if !host.is_callable(this) {
        return Err(HostError::TypeError(
            "Function.prototype.toString requires a function".to_string(),
        ));
    }
    let name_val = host.get_property(this, &key("name"))?;
    let name = if name_val.is_undefined() {
        String::new()
    } else {
        value_to_utf8(host, name_val)?
    };
    host.intern_utf8(&format!("function {name}() {{ [native code] }}"))
}

fn boolean_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    Ok(Value::from_bool(host.to_boolean(val)))
}

fn boolean_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let b = this.as_bool().ok_or_else(|| {
        HostError::TypeError("Boolean.prototype.toString requires a boolean".to_string())
    })?;
    host.intern_utf8(if b { "true" } else { "false" })
}

fn boolean_value_of(
    _host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let b = this.as_bool().ok_or_else(|| {
        HostError::TypeError("Boolean.prototype.valueOf requires a boolean".to_string())
    })?;
    Ok(Value::from_bool(b))
}

pub fn alloc_symbol(
    host: &mut dyn BuiltinHost,
    desc: Value,
    registered: bool,
) -> Result<Value, HostError> {
    let id = host.next_symbol_id();
    let desc_val = if desc.is_undefined() {
        Value::UNDEFINED
    } else {
        let g = host.roots().pin(desc);
        let s = host.to_string(desc)?;
        drop(g);
        s
    };
    let g = host.roots().pin(desc_val);
    let sym = host
        .heap_mut()
        .alloc(HeapCell::Symbol(SymbolData::new(id, desc_val, registered)))?;
    drop(g);
    Ok(sym)
}

fn install_symbol(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let sym_proto = host.intrinsics().symbol_proto;
    set_fn(host, sym_proto, "toString", 0, symbol_to_string)?;
    set_fn(host, sym_proto, "valueOf", 0, symbol_value_of)?;

    let ctor = set_ctor_prop(host, global, "Symbol", 0, symbol_ctor, sym_proto)?;
    let guard = host.roots().pin(ctor);
    set_fn(host, ctor, "for", 1, symbol_for)?;
    set_fn(host, ctor, "keyFor", 1, symbol_key_for)?;

    let well_known = [
        "iterator",
        "asyncIterator",
        "toStringTag",
        "hasInstance",
        "isConcatSpreadable",
        "species",
        "toPrimitive",
        "match",
        "matchAll",
        "replace",
        "search",
        "split",
        "unscopables",
    ];
    for name in well_known {
        let desc = host.intern_utf8(&format!("Symbol.{name}"))?;
        let dg = host.roots().pin(desc);
        let sym = alloc_symbol(host, desc, false)?;
        let sg = host.roots().pin(sym);
        set_data_prop(host, ctor, name, sym, false, false, false)?;
        drop(sg);
        drop(dg);
    }
    drop(guard);
    Ok(())
}

fn symbol_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let desc = args.first().copied().unwrap_or(Value::UNDEFINED);
    alloc_symbol(host, desc, false)
}

fn symbol_for(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let key_str = host.to_string(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let units = host.string_units(key_str).unwrap_or_default();
    if let Some(existing) = SYMBOL_REGISTRY.with(|r| r.borrow().get(&units).copied()) {
        if let Some(cell) = existing.as_cell() {
            if host.heap().is_alive(cell) {
                return Ok(existing);
            }
        }
    }
    let kg = host.roots().pin(key_str);
    let sym = alloc_symbol(host, key_str, true)?;
    let _pinned = host.roots().pin(sym);
    // Mantém vivo no registro global
    std::mem::forget(_pinned);
    SYMBOL_REGISTRY.with(|r| r.borrow_mut().insert(units, sym));
    drop(kg);
    Ok(sym)
}

fn symbol_key_for(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let sym = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !is_symbol(host, sym) {
        return Err(HostError::TypeError(
            "Symbol.keyFor requires a Symbol".to_string(),
        ));
    }
    if let Some(cell) = sym.as_cell() {
        if let Some(HeapCell::Symbol(data)) = host.heap().get(cell).map(|c| c.data()) {
            if data.registered {
                return Ok(data.description);
            }
        }
    }
    Ok(Value::UNDEFINED)
}

fn symbol_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if !is_symbol(host, this) {
        return Err(HostError::TypeError(
            "Symbol.prototype.toString requires a Symbol".to_string(),
        ));
    }
    let desc = this
        .as_cell()
        .and_then(|c| host.heap().get(c))
        .and_then(|c| match c.data() {
            HeapCell::Symbol(s) => Some(s.description),
            _ => None,
        })
        .unwrap_or(Value::UNDEFINED);
    let text = if desc.is_undefined() {
        String::new()
    } else {
        value_to_utf8(host, desc)?
    };
    host.intern_utf8(&format!("Symbol({text})"))
}

fn symbol_value_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if !is_symbol(host, this) {
        return Err(HostError::TypeError(
            "Symbol.prototype.valueOf requires a Symbol".to_string(),
        ));
    }
    Ok(this)
}

fn install_errors(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let err_proto = host.intrinsics().error_proto;
    let err_name = host.intern_utf8("Error")?;
    let empty_msg = host.intern_utf8("")?;
    set_data_prop(host, err_proto, "name", err_name, true, false, true)?;
    set_data_prop(host, err_proto, "message", empty_msg, true, false, true)?;
    set_fn(host, err_proto, "toString", 0, error_to_string)?;
    let _ = set_ctor_prop(host, global, "Error", 1, error_ctor, err_proto)?;

    let subclasses = [
        (
            "TypeError",
            host.intrinsics().type_error_proto,
            type_error_ctor
                as fn(&mut dyn BuiltinHost, Value, &[Value]) -> Result<Value, HostError>,
        ),
        (
            "RangeError",
            host.intrinsics().range_error_proto,
            range_error_ctor,
        ),
        (
            "ReferenceError",
            host.intrinsics().reference_error_proto,
            reference_error_ctor,
        ),
        (
            "SyntaxError",
            host.intrinsics().syntax_error_proto,
            syntax_error_ctor,
        ),
    ];
    for (name, proto, func) in subclasses {
        let n = host.intern_utf8(name)?;
        let m = host.intern_utf8("")?;
        set_data_prop(host, proto, "name", n, true, false, true)?;
        set_data_prop(host, proto, "message", m, true, false, true)?;
        let _ = set_ctor_prop(host, global, name, 1, func, proto)?;
    }

    for extra in ["URIError", "EvalError", "AggregateError"] {
        let proto = host.alloc_object(err_proto)?;
        let pg = host.roots().pin(proto);
        let n = host.intern_utf8(extra)?;
        let m = host.intern_utf8("")?;
        set_data_prop(host, proto, "name", n, true, false, true)?;
        set_data_prop(host, proto, "message", m, true, false, true)?;
        let ctor_fn = match extra {
            "URIError" => uri_error_ctor,
            "EvalError" => eval_error_ctor,
            _ => aggregate_error_ctor,
        };
        let _ = set_ctor_prop(host, global, extra, 1, ctor_fn, proto)?;
        drop(pg);
    }
    Ok(())
}

fn make_error_instance(
    host: &mut dyn BuiltinHost,
    proto: Value,
    name: &str,
    args: &[Value],
) -> Result<Value, HostError> {
    let err = host.alloc_object(proto)?;
    let guard = host.roots().pin(err);
    let n = host.intern_utf8(name)?;
    let ng = host.roots().pin(n);
    set_data_prop(host, err, "name", n, true, false, true)?;
    drop(ng);
    if let Some(msg) = args.first().copied() {
        if !msg.is_undefined() {
            let s = host.to_string(msg)?;
            let sg = host.roots().pin(s);
            set_data_prop(host, err, "message", s, true, false, true)?;
            drop(sg);
        }
    }
    drop(guard);
    Ok(err)
}

fn error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().error_proto;
    make_error_instance(host, p, "Error", args)
}
fn type_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().type_error_proto;
    make_error_instance(host, p, "TypeError", args)
}
fn range_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().range_error_proto;
    make_error_instance(host, p, "RangeError", args)
}
fn reference_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().reference_error_proto;
    make_error_instance(host, p, "ReferenceError", args)
}
fn syntax_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().syntax_error_proto;
    make_error_instance(host, p, "SyntaxError", args)
}
fn uri_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().error_proto;
    make_error_instance(host, p, "URIError", args)
}
fn eval_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let p = host.intrinsics().error_proto;
    make_error_instance(host, p, "EvalError", args)
}
fn aggregate_error_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let msg_args = if args.len() > 1 { &args[1..] } else { &[] };
    let p = host.intrinsics().error_proto;
    let err = make_error_instance(host, p, "AggregateError", msg_args)?;
    let guard = host.roots().pin(err);
    let errors = args.first().copied().unwrap_or(Value::UNDEFINED);
    set_data_prop(host, err, "errors", errors, true, false, true)?;
    drop(guard);
    Ok(err)
}

fn error_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    if !host.is_object(this) {
        return Err(HostError::TypeError(
            "Error.prototype.toString requires an object".to_string(),
        ));
    }
    let name_val = host.get_property(this, &key("name"))?;
    let name = if name_val.is_undefined() {
        "Error".to_string()
    } else {
        value_to_utf8(host, name_val)?
    };
    let msg_val = host.get_property(this, &key("message"))?;
    let msg = if msg_val.is_undefined() {
        String::new()
    } else {
        value_to_utf8(host, msg_val)?
    };
    let out = if name.is_empty() {
        msg
    } else if msg.is_empty() {
        name
    } else {
        format!("{name}: {msg}")
    };
    host.intern_utf8(&out)
}

#[allow(dead_code)]
fn _unused_desc(_d: PropertyDescriptor) {}
