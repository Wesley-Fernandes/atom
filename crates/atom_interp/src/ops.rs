//! Operações primitivas do interpretador (BC-02).
//!
//! A BC-02 implementa apenas o subconjunto numérico e booleano usado pelo
//! bytecode montado à mão. Coerções completas, strings e objetos entram na
//! BC-03; por isso `to_number` devolve `None` para células do heap.

use atom_value::Value;

/// ToBoolean para os valores imediatos (strings vazias são tratadas na BC-03).
pub(crate) fn truthy(value: Value) -> bool {
    if value.is_undefined() || value.is_null() || value == Value::FALSE {
        return false;
    }
    if value.is_number() {
        let number = value.as_f64().unwrap_or(f64::NAN);
        return number != 0.0 && !number.is_nan();
    }
    // Células são objetos/strings; objetos são sempre truthy.
    true
}

/// ToNumber para valores imediatos; células (strings/objetos) ficam para BC-03.
pub(crate) fn to_number(value: Value) -> Option<f64> {
    if value.is_number() {
        return value.as_f64().ok();
    }
    if value.is_undefined() {
        return Some(f64::NAN);
    }
    if value.is_null() {
        return Some(0.0);
    }
    if value == Value::TRUE {
        return Some(1.0);
    }
    if value == Value::FALSE {
        return Some(0.0);
    }
    None
}

/// ToInt32 conforme ECMAScript: módulo 2^32, interpretado com sinal.
pub(crate) fn to_int32(number: f64) -> i32 {
    if !number.is_finite() || number == 0.0 {
        return 0;
    }
    let truncated = number.trunc();
    let modulo = truncated.rem_euclid(4_294_967_296.0);
    (modulo as u32) as i32
}

/// Igualdade estrita (`===`) para o subconjunto de valores da BC-02.
pub(crate) fn strict_equal(left: Value, right: Value) -> bool {
    if left.is_number() && right.is_number() {
        let a = left.as_f64().unwrap_or(f64::NAN);
        let b = right.as_f64().unwrap_or(f64::NAN);
        return a == b;
    }
    left == right
}

/// Igualdade abstrata (`==`) para o subconjunto imediato da BC-02.
///
/// Cobre o par null/undefined e as conversões numéricas de booleano e número.
/// Strings e objetos entram na BC-03, quando esses valores passam a existir
/// no interpretador.
pub(crate) fn loose_equal(left: Value, right: Value) -> bool {
    let left_nullish = left.is_null() || left.is_undefined();
    let right_nullish = right.is_null() || right.is_undefined();
    if left_nullish || right_nullish {
        return left_nullish && right_nullish;
    }
    if strict_equal(left, right) {
        return true;
    }
    match (to_number(left), to_number(right)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Aplica uma operação binária; `None` quando algum operando não é numérico.
///
/// A convenção do bytecode é `esquerda = registrador`, `direita = acumulador`.
pub(crate) fn apply_binary(op: atom_bytecode::Op, left: Value, right: Value) -> Option<Value> {
    use atom_bytecode::Op::*;
    match op {
        StrictEq => return Some(Value::from_bool(strict_equal(left, right))),
        StrictNe => return Some(Value::from_bool(!strict_equal(left, right))),
        Eq => return Some(Value::from_bool(loose_equal(left, right))),
        Ne => return Some(Value::from_bool(!loose_equal(left, right))),
        Lt | Le | Gt | Ge => {
            let a = to_number(left)?;
            let b = to_number(right)?;
            let result = match op {
                Lt => a < b,
                Le => a <= b,
                Gt => a > b,
                Ge => a >= b,
                _ => unreachable!("braço restrito a comparações"),
            };
            return Some(Value::from_bool(result));
        }
        _ => {}
    }
    let a = to_number(left)?;
    let b = to_number(right)?;
    let number = match op {
        Add => a + b,
        Sub => a - b,
        Mul => a * b,
        Div => a / b,
        Mod => a % b,
        Pow => a.powf(b),
        BitOr => f64::from(to_int32(a) | to_int32(b)),
        BitXor => f64::from(to_int32(a) ^ to_int32(b)),
        BitAnd => f64::from(to_int32(a) & to_int32(b)),
        Shl => f64::from(to_int32(a).wrapping_shl(to_int32(b) as u32 & 31)),
        Shr => f64::from(to_int32(a).wrapping_shr(to_int32(b) as u32 & 31)),
        Ushr => {
            let shift = to_int32(b) as u32 & 31;
            f64::from((to_int32(a) as u32).wrapping_shr(shift))
        }
        _ => return None,
    };
    Some(Value::from_f64(number))
}

/// Aplica uma operação unária; `None` quando o operando não é numérico.
pub(crate) fn apply_unary(op: atom_bytecode::Op, value: Value) -> Option<Value> {
    use atom_bytecode::Op::*;
    match op {
        Not => return Some(Value::from_bool(!truthy(value))),
        Void => return Some(Value::UNDEFINED),
        ToNumber => return Some(Value::from_f64(to_number(value)?)),
        _ => {}
    }
    let number = to_number(value)?;
    let result = match op {
        Neg => Value::from_f64(-number),
        Pos => Value::from_f64(number),
        BitNot => Value::from_f64(f64::from(!to_int32(number))),
        Inc => Value::from_f64(number + 1.0),
        Dec => Value::from_f64(number - 1.0),
        _ => return None,
    };
    Some(result)
}
