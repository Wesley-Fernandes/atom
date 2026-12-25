use std::sync::atomic::{AtomicU64, Ordering};

use atom_objects::{BigIntData, BuiltinHost, HeapCell, HostError};
use atom_value::Value;
use num_bigint::{BigInt, Sign};

use crate::helpers::{
    format_number_js, is_bigint, set_ctor_prop, set_data_prop, set_fn, to_int32,
    to_integer_or_infinity, to_uint32, value_to_utf8,
};
use crate::std01_core::{parse_float_js, parse_int_js};

static RNG_STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);

pub fn install_number_math_bigint(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    install_number(host)?;
    install_math(host)?;
    install_bigint(host)?;
    Ok(())
}

fn install_number(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let num_proto = host.intrinsics().number_proto;
    set_fn(host, num_proto, "toString", 1, number_to_string)?;
    set_fn(host, num_proto, "toFixed", 1, number_to_fixed)?;
    set_fn(host, num_proto, "toExponential", 1, number_to_exponential)?;
    set_fn(host, num_proto, "toPrecision", 1, number_to_precision)?;
    set_fn(host, num_proto, "valueOf", 0, number_value_of)?;

    let ctor = set_ctor_prop(host, global, "Number", 1, number_ctor, num_proto)?;
    let guard = host.roots().pin(ctor);
    set_data_prop(
        host,
        ctor,
        "MAX_VALUE",
        Value::from_f64(f64::MAX),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "MIN_VALUE",
        Value::from_f64(f64::MIN_POSITIVE),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "NaN",
        Value::from_f64(f64::NAN),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "POSITIVE_INFINITY",
        Value::from_f64(f64::INFINITY),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "NEGATIVE_INFINITY",
        Value::from_f64(f64::NEG_INFINITY),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "MAX_SAFE_INTEGER",
        Value::from_f64(9_007_199_254_740_991.0),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "MIN_SAFE_INTEGER",
        Value::from_f64(-9_007_199_254_740_991.0),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        ctor,
        "EPSILON",
        Value::from_f64(f64::EPSILON),
        false,
        false,
        false,
    )?;

    set_fn(host, ctor, "isNaN", 1, number_is_nan)?;
    set_fn(host, ctor, "isFinite", 1, number_is_finite)?;
    set_fn(host, ctor, "isInteger", 1, number_is_integer)?;
    set_fn(host, ctor, "isSafeInteger", 1, number_is_safe_integer)?;
    set_fn(host, ctor, "parseInt", 2, number_parse_int)?;
    set_fn(host, ctor, "parseFloat", 1, number_parse_float)?;
    drop(guard);
    Ok(())
}

fn this_number(this: Value) -> Result<f64, HostError> {
    this.as_f64()
        .map_err(|_| HostError::TypeError("Number.prototype method requires a number".to_string()))
}

fn number_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    if args.is_empty() {
        return Ok(Value::from_f64(0.0));
    }
    let v = args[0];
    if is_bigint(host, v) {
        let bi = value_to_bigint(host, v)?;
        let f = bi.to_str_radix(10).parse::<f64>().unwrap_or(f64::INFINITY);
        return Ok(Value::from_f64(f));
    }
    Ok(Value::from_f64(host.to_number(v)?))
}

fn number_is_nan(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let is_nan = args
        .first()
        .copied()
        .and_then(|v| v.as_f64().ok())
        .is_some_and(f64::is_nan);
    Ok(Value::from_bool(is_nan))
}

fn number_is_finite(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let is_fin = args
        .first()
        .copied()
        .and_then(|v| v.as_f64().ok())
        .is_some_and(f64::is_finite);
    Ok(Value::from_bool(is_fin))
}

fn number_is_integer(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let is_int = args
        .first()
        .copied()
        .and_then(|v| v.as_f64().ok())
        .is_some_and(|n| n.is_finite() && n.trunc() == n);
    Ok(Value::from_bool(is_int))
}

fn number_is_safe_integer(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let is_safe = args
        .first()
        .copied()
        .and_then(|v| v.as_f64().ok())
        .is_some_and(|n| n.is_finite() && n.trunc() == n && n.abs() <= 9_007_199_254_740_991.0);
    Ok(Value::from_bool(is_safe))
}

fn number_parse_int(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let text = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let radix = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => to_int32(host, v)?,
        _ => 0,
    };
    Ok(Value::from_f64(parse_int_js(&text, radix)))
}

fn number_parse_float(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let text = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_f64(parse_float_js(&text)))
}

pub fn number_to_radix_string(n: f64, radix: u32) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_string();
    }
    if radix == 10 {
        return format_number_js(n);
    }
    let neg = n.is_sign_negative();
    let mut val = n.abs().trunc();
    let mut digits = Vec::new();
    let r = f64::from(radix);
    while val >= 1.0 {
        let rem = (val % r) as u32;
        digits.push(char::from_digit(rem, radix).unwrap_or('0'));
        val = (val / r).floor();
    }
    if digits.is_empty() {
        digits.push('0');
    }
    if neg {
        digits.push('-');
    }
    digits.into_iter().rev().collect()
}

fn number_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = this_number(this)?;
    let radix = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            let r = to_integer_or_infinity(host, v)?;
            if !(2.0..=36.0).contains(&r) {
                return Err(HostError::RangeError(
                    "toString() radix argument must be between 2 and 36".to_string(),
                ));
            }
            r as u32
        }
        _ => 10,
    };
    host.intern_utf8(&number_to_radix_string(n, radix))
}

fn number_to_fixed(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = this_number(this)?;
    let f = match args.first().copied() {
        Some(v) if !v.is_undefined() => to_integer_or_infinity(host, v)?,
        _ => 0.0,
    };
    if !(0.0..=100.0).contains(&f) {
        return Err(HostError::RangeError(
            "toFixed() digits argument must be between 0 and 100".to_string(),
        ));
    }
    if !n.is_finite() || n.abs() >= 1e21 {
        return host.intern_utf8(&format_number_js(n));
    }
    let prec = f as usize;
    host.intern_utf8(&format!("{n:.prec$}"))
}

fn number_to_exponential(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = this_number(this)?;
    if !n.is_finite() {
        return host.intern_utf8(&format_number_js(n));
    }
    let f = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            let d = to_integer_or_infinity(host, v)?;
            if !(0.0..=100.0).contains(&d) {
                return Err(HostError::RangeError(
                    "toExponential() argument must be between 0 and 100".to_string(),
                ));
            }
            Some(d as usize)
        }
        _ => None,
    };
    let s = match f {
        Some(prec) => format!("{n:.prec$e}"),
        None => format!("{n:e}"),
    };
    let normalized = normalize_exp_notation(&s);
    host.intern_utf8(&normalized)
}

fn number_to_precision(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = this_number(this)?;
    let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    if arg.is_undefined() {
        return host.intern_utf8(&format_number_js(n));
    }
    let p = to_integer_or_infinity(host, arg)?;
    if !n.is_finite() {
        return host.intern_utf8(&format_number_js(n));
    }
    if !(1.0..=100.0).contains(&p) {
        return Err(HostError::RangeError(
            "toPrecision() argument must be between 1 and 100".to_string(),
        ));
    }
    let prec = p as usize;
    let s = format!("{n:.prec$e}");
    host.intern_utf8(&normalize_exp_notation(&s))
}

fn normalize_exp_notation(s: &str) -> String {
    if let Some((mantissa, exp)) = s.split_once('e') {
        if let Ok(e) = exp.parse::<i32>() {
            if e >= 0 {
                return format!("{mantissa}e+{e}");
            }
            return format!("{mantissa}e{e}");
        }
    }
    s.to_string()
}

fn number_value_of(
    _host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let n = this_number(this)?;
    Ok(Value::from_f64(n))
}

fn install_math(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let math = host.alloc_object(host.intrinsics().object_proto)?;
    let guard = host.roots().pin(math);

    set_data_prop(
        host,
        math,
        "E",
        Value::from_f64(std::f64::consts::E),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "LN10",
        Value::from_f64(std::f64::consts::LN_10),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "LN2",
        Value::from_f64(std::f64::consts::LN_2),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "LOG2E",
        Value::from_f64(std::f64::consts::LOG2_E),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "LOG10E",
        Value::from_f64(std::f64::consts::LOG10_E),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "PI",
        Value::from_f64(std::f64::consts::PI),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "SQRT1_2",
        Value::from_f64(std::f64::consts::FRAC_1_SQRT_2),
        false,
        false,
        false,
    )?;
    set_data_prop(
        host,
        math,
        "SQRT2",
        Value::from_f64(std::f64::consts::SQRT_2),
        false,
        false,
        false,
    )?;

    set_fn(host, math, "abs", 1, math_abs)?;
    set_fn(host, math, "acos", 1, math_acos)?;
    set_fn(host, math, "acosh", 1, math_acosh)?;
    set_fn(host, math, "asin", 1, math_asin)?;
    set_fn(host, math, "asinh", 1, math_asinh)?;
    set_fn(host, math, "atan", 1, math_atan)?;
    set_fn(host, math, "atanh", 1, math_atanh)?;
    set_fn(host, math, "atan2", 2, math_atan2)?;
    set_fn(host, math, "cbrt", 1, math_cbrt)?;
    set_fn(host, math, "ceil", 1, math_ceil)?;
    set_fn(host, math, "clz32", 1, math_clz32)?;
    set_fn(host, math, "cos", 1, math_cos)?;
    set_fn(host, math, "cosh", 1, math_cosh)?;
    set_fn(host, math, "exp", 1, math_exp)?;
    set_fn(host, math, "expm1", 1, math_expm1)?;
    set_fn(host, math, "floor", 1, math_floor)?;
    set_fn(host, math, "fround", 1, math_fround)?;
    set_fn(host, math, "hypot", 2, math_hypot)?;
    set_fn(host, math, "imul", 2, math_imul)?;
    set_fn(host, math, "log", 1, math_log)?;
    set_fn(host, math, "log1p", 1, math_log1p)?;
    set_fn(host, math, "log2", 1, math_log2)?;
    set_fn(host, math, "log10", 1, math_log10)?;
    set_fn(host, math, "max", 2, math_max)?;
    set_fn(host, math, "min", 2, math_min)?;
    set_fn(host, math, "pow", 2, math_pow)?;
    set_fn(host, math, "random", 0, math_random)?;
    set_fn(host, math, "round", 1, math_round)?;
    set_fn(host, math, "sign", 1, math_sign)?;
    set_fn(host, math, "sin", 1, math_sin)?;
    set_fn(host, math, "sinh", 1, math_sinh)?;
    set_fn(host, math, "sqrt", 1, math_sqrt)?;
    set_fn(host, math, "tan", 1, math_tan)?;
    set_fn(host, math, "tanh", 1, math_tanh)?;
    set_fn(host, math, "trunc", 1, math_trunc)?;

    set_data_prop(host, global, "Math", math, true, false, true)?;
    drop(guard);
    Ok(())
}

fn arg_num(host: &mut dyn BuiltinHost, args: &[Value], idx: usize) -> Result<f64, HostError> {
    host.to_number(args.get(idx).copied().unwrap_or(Value::UNDEFINED))
}

macro_rules! unary_math {
    ($name:ident, $op:expr) => {
        fn $name(
            host: &mut dyn BuiltinHost,
            _this: Value,
            args: &[Value],
        ) -> Result<Value, HostError> {
            let x = arg_num(host, args, 0)?;
            Ok(Value::from_f64(($op)(x)))
        }
    };
}

unary_math!(math_abs, f64::abs);
unary_math!(math_acos, f64::acos);
unary_math!(math_acosh, f64::acosh);
unary_math!(math_asin, f64::asin);
unary_math!(math_asinh, f64::asinh);
unary_math!(math_atan, f64::atan);
unary_math!(math_atanh, f64::atanh);
unary_math!(math_cbrt, f64::cbrt);
unary_math!(math_ceil, f64::ceil);
unary_math!(math_cos, f64::cos);
unary_math!(math_cosh, f64::cosh);
unary_math!(math_exp, f64::exp);
unary_math!(math_expm1, f64::exp_m1);
unary_math!(math_floor, f64::floor);
unary_math!(math_fround, |x: f64| f64::from(x as f32));
unary_math!(math_log, f64::ln);
unary_math!(math_log1p, f64::ln_1p);
unary_math!(math_log2, f64::log2);
unary_math!(math_log10, f64::log10);
unary_math!(math_sin, f64::sin);
unary_math!(math_sinh, f64::sinh);
unary_math!(math_sqrt, f64::sqrt);
unary_math!(math_tan, f64::tan);
unary_math!(math_tanh, f64::tanh);
unary_math!(math_trunc, f64::trunc);

fn math_atan2(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let y = arg_num(host, args, 0)?;
    let x = arg_num(host, args, 1)?;
    Ok(Value::from_f64(y.atan2(x)))
}

fn math_clz32(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = to_uint32(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_f64(f64::from(n.leading_zeros())))
}

fn math_hypot(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let mut sum_sq = 0.0_f64;
    let mut max_abs = 0.0_f64;
    let mut has_inf = false;
    let mut has_nan = false;
    let mut vals = Vec::with_capacity(args.len());
    for &arg in args {
        let v = host.to_number(arg)?.abs();
        if v.is_infinite() {
            has_inf = true;
        } else if v.is_nan() {
            has_nan = true;
        } else if v > max_abs {
            max_abs = v;
        }
        vals.push(v);
    }
    if has_inf {
        return Ok(Value::from_f64(f64::INFINITY));
    }
    if has_nan {
        return Ok(Value::from_f64(f64::NAN));
    }
    if max_abs == 0.0 {
        return Ok(Value::from_f64(0.0));
    }
    for v in vals {
        let scaled = v / max_abs;
        sum_sq += scaled * scaled;
    }
    Ok(Value::from_f64(max_abs * sum_sq.sqrt()))
}

fn math_imul(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let a = to_int32(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let b = to_int32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_i32(a.wrapping_mul(b)))
}

fn math_max(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let mut highest = f64::NEG_INFINITY;
    for &arg in args {
        let n = host.to_number(arg)?;
        if n.is_nan() {
            return Ok(Value::from_f64(f64::NAN));
        }
        if n > highest || (n == 0.0 && highest == 0.0 && !n.is_sign_negative()) {
            highest = n;
        }
    }
    Ok(Value::from_f64(highest))
}

fn math_min(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let mut lowest = f64::INFINITY;
    for &arg in args {
        let n = host.to_number(arg)?;
        if n.is_nan() {
            return Ok(Value::from_f64(f64::NAN));
        }
        if n < lowest || (n == 0.0 && lowest == 0.0 && n.is_sign_negative()) {
            lowest = n;
        }
    }
    Ok(Value::from_f64(lowest))
}

fn math_pow(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let base = arg_num(host, args, 0)?;
    let exp = arg_num(host, args, 1)?;
    if exp.is_nan() {
        return Ok(Value::from_f64(f64::NAN));
    }
    if exp == 0.0 {
        return Ok(Value::from_f64(1.0));
    }
    if base.abs() == 1.0 && exp.is_infinite() {
        return Ok(Value::from_f64(f64::NAN));
    }
    Ok(Value::from_f64(base.powf(exp)))
}

fn math_random(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let mut x = RNG_STATE.load(Ordering::Relaxed);
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    RNG_STATE.store(x, Ordering::Relaxed);
    let bits = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
    let unit = ((bits >> 11) as f64) / ((1u64 << 53) as f64);
    Ok(Value::from_f64(unit))
}

fn math_round(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let x = arg_num(host, args, 0)?;
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return Ok(Value::from_f64(x));
    }
    if (-0.5..0.0).contains(&x) {
        return Ok(Value::from_f64(-0.0));
    }
    Ok(Value::from_f64((x + 0.5).floor()))
}

fn math_sign(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let x = arg_num(host, args, 0)?;
    if x.is_nan() || x == 0.0 {
        return Ok(Value::from_f64(x));
    }
    Ok(Value::from_f64(if x > 0.0 { 1.0 } else { -1.0 }))
}

fn install_bigint(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let bi_proto = host.intrinsics().bigint_proto;
    set_fn(host, bi_proto, "toString", 1, bigint_to_string)?;
    set_fn(host, bi_proto, "valueOf", 0, bigint_value_of)?;

    let ctor = set_ctor_prop(host, global, "BigInt", 1, bigint_ctor, bi_proto)?;
    let guard = host.roots().pin(ctor);
    set_fn(host, ctor, "asIntN", 2, bigint_as_int_n)?;
    set_fn(host, ctor, "asUintN", 2, bigint_as_uint_n)?;
    drop(guard);
    Ok(())
}

pub fn alloc_bigint(host: &mut dyn BuiltinHost, bi: &BigInt) -> Result<Value, HostError> {
    let (sign, digits) = bi.to_u32_digits();
    let data = BigIntData::from_parts(sign == Sign::Minus, digits);
    Ok(host.heap_mut().alloc(HeapCell::BigInt(data))?)
}

pub fn value_to_bigint(host: &dyn BuiltinHost, value: Value) -> Result<BigInt, HostError> {
    let cell = value
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected a BigInt".to_string()))?;
    match host.heap().get(cell).map(|c| c.data()) {
        Some(HeapCell::BigInt(data)) => {
            if data.is_zero() {
                Ok(BigInt::from(0))
            } else {
                let sign = if data.negative {
                    Sign::Minus
                } else {
                    Sign::Plus
                };
                Ok(BigInt::new(sign, data.digits.clone()))
            }
        }
        _ => Err(HostError::TypeError("Expected a BigInt".to_string())),
    }
}

pub fn parse_bigint_str(text: &str) -> Result<BigInt, HostError> {
    let s = text.trim();
    if s.is_empty() {
        return Ok(BigInt::from(0));
    }
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    let (radix, digits) =
        if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            (16, r)
        } else if let Some(r) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
            (8, r)
        } else if let Some(r) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
            (2, r)
        } else {
            (10, rest)
        };
    if (radix != 10 && neg) || digits.is_empty() {
        return Err(HostError::SyntaxError(format!(
            "Cannot convert {text} to a BigInt"
        )));
    }
    let parsed = BigInt::parse_bytes(digits.as_bytes(), radix)
        .ok_or_else(|| HostError::SyntaxError(format!("Cannot convert {text} to a BigInt")))?;
    Ok(if neg { -parsed } else { parsed })
}

fn bigint_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    if is_bigint(host, arg) {
        return Ok(arg);
    }
    if let Some(b) = arg.as_bool() {
        return alloc_bigint(host, &BigInt::from(i32::from(b)));
    }
    if let Ok(n) = arg.as_f64() {
        if !n.is_finite() || n.trunc() != n {
            return Err(HostError::RangeError(
                "The number cannot be converted to a BigInt because it is not an integer"
                    .to_string(),
            ));
        }
        let s = format!("{n:.0}");
        let bi = parse_bigint_str(&s)?;
        return alloc_bigint(host, &bi);
    }
    let s = value_to_utf8(host, arg)?;
    let bi = parse_bigint_str(&s)?;
    alloc_bigint(host, &bi)
}

fn bigint_as_int_n(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let bits = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if bits < 0.0 || bits > (usize::MAX as f64) {
        return Err(HostError::RangeError(
            "Invalid bits for BigInt.asIntN".to_string(),
        ));
    }
    let bi = value_to_bigint(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let bits = bits as usize;
    if bits == 0 {
        return alloc_bigint(host, &BigInt::from(0));
    }
    let modulus = BigInt::from(1u8) << bits;
    let mut rem = ((&bi % &modulus) + &modulus) % &modulus;
    let half = &modulus >> 1;
    if rem >= half {
        rem -= &modulus;
    }
    alloc_bigint(host, &rem)
}

fn bigint_as_uint_n(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let bits = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    if bits < 0.0 || bits > (usize::MAX as f64) {
        return Err(HostError::RangeError(
            "Invalid bits for BigInt.asUintN".to_string(),
        ));
    }
    let bi = value_to_bigint(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let bits = bits as usize;
    if bits == 0 {
        return alloc_bigint(host, &BigInt::from(0));
    }
    let modulus = BigInt::from(1u8) << bits;
    let rem = ((&bi % &modulus) + &modulus) % &modulus;
    alloc_bigint(host, &rem)
}

fn bigint_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let bi = value_to_bigint(host, this)?;
    let radix = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            let r = to_integer_or_infinity(host, v)?;
            if !(2.0..=36.0).contains(&r) {
                return Err(HostError::RangeError(
                    "toString() radix argument must be between 2 and 36".to_string(),
                ));
            }
            r as u32
        }
        _ => 10,
    };
    let s = if bi.sign() == Sign::Minus {
        format!("-{}", (-bi).to_str_radix(radix))
    } else {
        bi.to_str_radix(radix)
    };
    host.intern_utf8(&s)
}

fn bigint_value_of(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let _ = value_to_bigint(host, this)?;
    Ok(this)
}
