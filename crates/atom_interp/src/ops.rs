//! Operações binárias e unárias com coerções ECMAScript completas (BC-03).
//!
//! A convenção do bytecode continua `esquerda = registrador`,
//! `direita = acumulador`. Strings são células UTF-16; todas as conversões
//! que carregam células usam `RootGuard` sempre que podem alocar.

use std::cmp::Ordering;

use atom_bytecode::Op;
use atom_value::Value;

use crate::RuntimeError;
use crate::convert::Hint;
use crate::runtime::Runtime;

/// ToInt32 conforme ECMAScript: módulo 2^32, interpretado com sinal.
pub(crate) fn to_int32(number: f64) -> i32 {
    if !number.is_finite() || number == 0.0 {
        return 0;
    }
    let truncated = number.trunc();
    let modulo = truncated.rem_euclid(4_294_967_296.0);
    (modulo as u32) as i32
}

fn same_string(rt: &Runtime, left: Value, right: Value) -> bool {
    let Some(left_len) = rt.string_len(left) else {
        return false;
    };
    let Some(right_len) = rt.string_len(right) else {
        return false;
    };
    if left_len != right_len {
        return false;
    }
    match (rt.units(left), rt.units(right)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Igualdade estrita (`===`): números por valor, strings por conteúdo e
/// objetos/arrays por identidade de célula.
pub(crate) fn strict_equal(rt: &Runtime, left: Value, right: Value) -> bool {
    if left.is_number() && right.is_number() {
        return left.as_f64().ok() == right.as_f64().ok();
    }
    let left_string = rt.is_string(left);
    let right_string = rt.is_string(right);
    if left_string || right_string {
        return left_string && right_string && same_string(rt, left, right);
    }
    if crate::bigint::is_bigint(rt, left) || crate::bigint::is_bigint(rt, right) {
        return match (
            crate::bigint::heap_bigint(rt, left),
            crate::bigint::heap_bigint(rt, right),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
    }
    if left.is_cell() || right.is_cell() {
        return left.as_cell().is_some() && left.as_cell() == right.as_cell();
    }
    left == right
}

/// Igualdade `SameValueZero` usada por `Array.prototype.includes`.
pub(crate) fn same_value_zero(rt: &Runtime, left: Value, right: Value) -> bool {
    if let (Ok(a), Ok(b)) = (left.as_f64(), right.as_f64())
        && a.is_nan()
        && b.is_nan()
    {
        return true;
    }
    strict_equal(rt, left, right)
}

/// Igualdade abstrata (`==`) com as conversões de primitivos e objetos.
pub(crate) fn loose_equal(
    rt: &mut Runtime,
    left: Value,
    right: Value,
) -> Result<bool, RuntimeError> {
    if strict_equal(rt, left, right) {
        return Ok(true);
    }
    let left_nullish = left.is_null() || left.is_undefined();
    let right_nullish = right.is_null() || right.is_undefined();
    if left_nullish || right_nullish {
        return Ok(left_nullish && right_nullish);
    }
    if left.is_number() && right.is_number() {
        return Ok(false);
    }
    if left.is_boolean() {
        let number = if left == Value::TRUE { 1.0 } else { 0.0 };
        return loose_equal(rt, Value::from_f64(number), right);
    }
    if right.is_boolean() {
        let number = if right == Value::TRUE { 1.0 } else { 0.0 };
        return loose_equal(rt, left, Value::from_f64(number));
    }
    let left_bigint = crate::bigint::is_bigint(rt, left);
    let right_bigint = crate::bigint::is_bigint(rt, right);
    if left_bigint || right_bigint {
        if left_bigint && right_bigint {
            return Ok(strict_equal(rt, left, right));
        }
        let (big, other) = if left_bigint {
            (left, right)
        } else {
            (right, left)
        };
        let Some(bi) = crate::bigint::heap_bigint(rt, big) else {
            return Ok(false);
        };
        if other.is_number() {
            let number = other.as_f64().unwrap_or(f64::NAN);
            return Ok(crate::bigint::bigint_equals_number(&bi, number));
        }
        if rt.is_string(other) {
            let units = rt.units(other)?;
            let text = String::from_utf16_lossy(&units);
            return Ok(crate::bigint::parse_bigint_text(&text)
                .map(|parsed| parsed == bi)
                .unwrap_or(false));
        }
        if rt.is_object_like(other) {
            let primitive = rt.coerce_primitive(other, Hint::Default)?;
            let guard = rt.pin(primitive);
            let result = loose_equal(rt, big, primitive);
            drop(guard);
            return result;
        }
        return Ok(false);
    }
    let left_string = rt.is_string(left);
    let right_string = rt.is_string(right);
    if (left.is_number() && right_string) || (left_string && right.is_number()) {
        let a = rt.coerce_number(left)?;
        let b = rt.coerce_number(right)?;
        return Ok(a == b);
    }
    if rt.is_object_like(left) && (right.is_number() || right_string) {
        let primitive = rt.coerce_primitive(left, Hint::Default)?;
        let guard = rt.pin(primitive);
        let result = loose_equal(rt, primitive, right);
        drop(guard);
        return result;
    }
    if rt.is_object_like(right) && (left.is_number() || left_string) {
        let primitive = rt.coerce_primitive(right, Hint::Default)?;
        let guard = rt.pin(primitive);
        let result = loose_equal(rt, left, primitive);
        drop(guard);
        return result;
    }
    Ok(false)
}

fn is_odd_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0 && (value % 2.0).abs() == 1.0
}

/// `Number::exponentiate` da especificação, com os casos especiais de zero,
/// infinito e base negativa.
fn js_pow(base: f64, exponent: f64) -> f64 {
    if exponent.is_nan() {
        return f64::NAN;
    }
    if exponent == 0.0 {
        return 1.0;
    }
    if base.is_nan() {
        return f64::NAN;
    }
    if base.is_infinite() {
        if base > 0.0 {
            return if exponent > 0.0 { f64::INFINITY } else { 0.0 };
        }
        let odd = is_odd_integer(exponent);
        if exponent > 0.0 {
            return if odd {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        return if odd { -0.0 } else { 0.0 };
    }
    if base == 0.0 {
        let negative_zero = base.is_sign_negative();
        let odd = is_odd_integer(exponent);
        if exponent > 0.0 {
            return if negative_zero && odd { -0.0 } else { 0.0 };
        }
        return if negative_zero && odd {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if exponent.is_infinite() {
        if base.abs() == 1.0 {
            return f64::NAN;
        }
        let greater = base.abs() > 1.0;
        return if greater == (exponent > 0.0) {
            f64::INFINITY
        } else {
            0.0
        };
    }
    if base < 0.0 && exponent.fract() != 0.0 {
        return f64::NAN;
    }
    base.powf(exponent)
}

fn add(rt: &mut Runtime, left: Value, right: Value) -> Result<Value, RuntimeError> {
    let left_primitive = rt.coerce_primitive(left, Hint::Default)?;
    let left_guard = rt.pin(left_primitive);
    let right_primitive = rt.coerce_primitive(right, Hint::Default)?;
    let right_guard = rt.pin(right_primitive);
    let result = if rt.is_string(left_primitive) || rt.is_string(right_primitive) {
        let left_string = rt.coerce_string(left_primitive)?;
        let left_string_guard = rt.pin(left_string);
        let right_string = rt.coerce_string(right_primitive)?;
        let right_string_guard = rt.pin(right_string);
        let result = rt.concat_strings(left_string, right_string);
        drop(right_string_guard);
        drop(left_string_guard);
        result
    } else if crate::bigint::is_bigint(rt, left_primitive)
        || crate::bigint::is_bigint(rt, right_primitive)
    {
        match (
            crate::bigint::heap_bigint(rt, left_primitive),
            crate::bigint::heap_bigint(rt, right_primitive),
        ) {
            (Some(a), Some(b)) => crate::bigint::binary_bigint(Op::Add, &a, &b)
                .and_then(|sum| crate::bigint::alloc_bigint(rt, &sum)),
            _ => Err(RuntimeError::TypeError(
                "Cannot mix BigInt and other types, use explicit conversions".to_string(),
            )),
        }
    } else {
        let a = rt.coerce_number(left_primitive)?;
        let b = rt.coerce_number(right_primitive)?;
        Ok(Value::from_f64(a + b))
    };
    drop(right_guard);
    drop(left_guard);
    result
}

fn compare(rt: &mut Runtime, op: Op, left: Value, right: Value) -> Result<bool, RuntimeError> {
    let left_primitive = rt.coerce_primitive(left, Hint::Number)?;
    let left_guard = rt.pin(left_primitive);
    let right_primitive = rt.coerce_primitive(right, Hint::Number)?;
    let right_guard = rt.pin(right_primitive);
    let left_bigint = crate::bigint::is_bigint(rt, left_primitive);
    let right_bigint = crate::bigint::is_bigint(rt, right_primitive);
    let ordering = if left_bigint || right_bigint {
        if left_bigint && right_bigint {
            match (
                crate::bigint::heap_bigint(rt, left_primitive),
                crate::bigint::heap_bigint(rt, right_primitive),
            ) {
                (Some(a), Some(b)) => Some(a.cmp(&b)),
                _ => None,
            }
        } else {
            let (big_value, other) = if left_bigint {
                (left_primitive, right_primitive)
            } else {
                (right_primitive, left_primitive)
            };
            let Some(bi) = crate::bigint::heap_bigint(rt, big_value) else {
                return Ok(false);
            };
            let number = rt.coerce_number(other)?;
            match crate::bigint::compare_bigint_number(&bi, number) {
                Some(ordering) if left_bigint => Some(ordering),
                Some(ordering) => Some(ordering.reverse()),
                None => None,
            }
        }
    } else if rt.is_string(left_primitive) && rt.is_string(right_primitive) {
        let left_units = rt.units(left_primitive)?;
        let right_units = rt.units(right_primitive)?;
        Some(left_units.cmp(&right_units))
    } else {
        let a = rt.coerce_number(left_primitive)?;
        let b = rt.coerce_number(right_primitive)?;
        if a.is_nan() || b.is_nan() {
            None
        } else {
            a.partial_cmp(&b)
        }
    };
    drop(right_guard);
    drop(left_guard);
    Ok(match op {
        Op::Lt => matches!(ordering, Some(Ordering::Less)),
        Op::Le => matches!(ordering, Some(Ordering::Less | Ordering::Equal)),
        Op::Gt => matches!(ordering, Some(Ordering::Greater)),
        Op::Ge => matches!(ordering, Some(Ordering::Greater | Ordering::Equal)),
        _ => false,
    })
}

/// Aplica uma operação binária.
pub(crate) fn binary(
    rt: &mut Runtime,
    op: Op,
    left: Value,
    right: Value,
) -> Result<Value, RuntimeError> {
    use Op::*;
    match op {
        StrictEq => return Ok(Value::from_bool(strict_equal(rt, left, right))),
        StrictNe => return Ok(Value::from_bool(!strict_equal(rt, left, right))),
        Eq => return Ok(Value::from_bool(loose_equal(rt, left, right)?)),
        Ne => return Ok(Value::from_bool(!loose_equal(rt, left, right)?)),
        Lt | Le | Gt | Ge => return Ok(Value::from_bool(compare(rt, op, left, right)?)),
        Add => return add(rt, left, right),
        _ => {}
    }
    let left_primitive = rt.coerce_primitive(left, Hint::Number)?;
    let left_guard = rt.pin(left_primitive);
    let right_primitive = rt.coerce_primitive(right, Hint::Number)?;
    let right_guard = rt.pin(right_primitive);
    let result = if crate::bigint::is_bigint(rt, left_primitive)
        || crate::bigint::is_bigint(rt, right_primitive)
    {
        match (
            crate::bigint::heap_bigint(rt, left_primitive),
            crate::bigint::heap_bigint(rt, right_primitive),
        ) {
            (Some(a), Some(b)) => crate::bigint::binary_bigint(op, &a, &b)
                .and_then(|value| crate::bigint::alloc_bigint(rt, &value)),
            _ => Err(RuntimeError::TypeError(
                "Cannot mix BigInt and other types, use explicit conversions".to_string(),
            )),
        }
    } else {
        let a = rt.coerce_number(left_primitive)?;
        let b = rt.coerce_number(right_primitive)?;
        match op {
            Sub | Mul | Div | Mod | Pow => {
                let number = match op {
                    Sub => a - b,
                    Mul => a * b,
                    Div => a / b,
                    Mod => a % b,
                    Pow => js_pow(a, b),
                    _ => unreachable!("braço restrito a aritmética"),
                };
                Ok(Value::from_f64(number))
            }
            BitOr | BitXor | BitAnd | Shl | Shr | Ushr => {
                let ia = to_int32(a);
                let ib = to_int32(b);
                let shift = (ib as u32) & 31;
                let result = match op {
                    BitOr => f64::from(ia | ib),
                    BitXor => f64::from(ia ^ ib),
                    BitAnd => f64::from(ia & ib),
                    Shl => f64::from(ia.wrapping_shl(shift)),
                    Shr => f64::from(ia.wrapping_shr(shift)),
                    Ushr => f64::from((ia as u32).wrapping_shr(shift)),
                    _ => unreachable!("braço restrito a operações bitwise"),
                };
                Ok(Value::from_f64(result))
            }
            _ => Err(RuntimeError::UnsupportedInstruction { pc: 0, op }),
        }
    };
    drop(right_guard);
    drop(left_guard);
    result
}

/// Aplica uma operação unária.
pub(crate) fn unary(rt: &mut Runtime, op: Op, value: Value) -> Result<Value, RuntimeError> {
    use Op::*;
    if crate::bigint::is_bigint(rt, value)
        && matches!(op, Neg | Pos | BitNot | Inc | Dec | ToNumber)
    {
        if op == ToNumber {
            return Err(RuntimeError::TypeError(
                "Cannot convert a BigInt value to a number".to_string(),
            ));
        }
        let bi = crate::bigint::heap_bigint(rt, value).expect("valor BigInt verificado");
        let result = crate::bigint::unary_bigint(op, &bi)?;
        return crate::bigint::alloc_bigint(rt, &result);
    }
    match op {
        Not => Ok(Value::from_bool(!rt.coerce_boolean(value))),
        Void => Ok(Value::UNDEFINED),
        Typeof => rt.typeof_value(value),
        ToNumber => Ok(Value::from_f64(rt.coerce_number(value)?)),
        ToString => rt.coerce_string(value),
        ToPropertyKey => rt.coerce_property_key(value),
        Neg => Ok(Value::from_f64(-rt.coerce_number(value)?)),
        Pos => Ok(Value::from_f64(rt.coerce_number(value)?)),
        BitNot => {
            let number = rt.coerce_number(value)?;
            Ok(Value::from_f64(f64::from(!to_int32(number))))
        }
        Inc => {
            let number = rt.coerce_number(value)?;
            Ok(Value::from_f64(number + 1.0))
        }
        Dec => {
            let number = rt.coerce_number(value)?;
            Ok(Value::from_f64(number - 1.0))
        }
        _ => Err(RuntimeError::UnsupportedInstruction { pc: 0, op }),
    }
}
