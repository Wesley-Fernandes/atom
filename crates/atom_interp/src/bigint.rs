//! Suporte a valores `BigInt` no interpretador (C.3).
//!
//! Literais vêm do pool de constantes como texto decimal; operações binárias
//! e unárias seguem as regras ECMAScript (mistura com `Number` lança
//! `TypeError`, divisão/módulo por zero lança `RangeError`).

use std::cmp::Ordering;

use atom_bytecode::Op;
use atom_objects::{BigIntData, HeapCell};
use atom_value::Value;
use num_bigint::{BigInt, Sign};

use crate::RuntimeError;
use crate::runtime::Runtime;

fn to_error(message: &str) -> RuntimeError {
    RuntimeError::TypeError(message.to_string())
}

pub(crate) fn heap_bigint(rt: &Runtime, value: Value) -> Option<BigInt> {
    let cell = value.as_cell()?;
    let HeapCell::BigInt(data) = rt.heap.get(cell).map(|cell| cell.data())? else {
        return None;
    };
    if data.is_zero() {
        return Some(BigInt::from(0));
    }
    let sign = if data.negative {
        Sign::Minus
    } else {
        Sign::Plus
    };
    Some(BigInt::new(sign, data.digits.clone()))
}

pub(crate) fn is_bigint(rt: &Runtime, value: Value) -> bool {
    let Some(cell) = value.as_cell() else {
        return false;
    };
    matches!(
        rt.heap.get(cell).map(|cell| cell.data()),
        Some(HeapCell::BigInt(_))
    )
}

pub(crate) fn alloc_bigint(rt: &mut Runtime, value: &BigInt) -> Result<Value, RuntimeError> {
    let (sign, digits) = value.to_u32_digits();
    let data = BigIntData::from_parts(sign == Sign::Minus, digits);
    Ok(rt.heap.alloc(HeapCell::BigInt(data))?)
}

/// Interpreta texto de string ECMAScript como BigInt (`StringToBigInt`).
pub(crate) fn parse_bigint_text(text: &str) -> Result<BigInt, RuntimeError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(BigInt::from(0));
    }
    let (negative, rest) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (false, rest)
    } else {
        (false, trimmed)
    };
    let (radix, digits) =
        if let Some(rest) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            (16u32, rest)
        } else if let Some(rest) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
            (8, rest)
        } else if let Some(rest) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
            (2, rest)
        } else {
            (10, rest)
        };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(RuntimeError::SyntaxError(format!(
            "Cannot convert {text} to a BigInt"
        )));
    }
    let parsed = BigInt::parse_bytes(digits.as_bytes(), radix)
        .ok_or_else(|| RuntimeError::SyntaxError(format!("Cannot convert {text} to a BigInt")))?;
    Ok(if negative { -parsed } else { parsed })
}

pub(crate) fn parse_bigint_units(units: &[u16]) -> Result<BigInt, RuntimeError> {
    let text = String::from_utf16_lossy(units);
    parse_bigint_text(&text)
}

/// Compara um `BigInt` com um `Number` segundo a comparação abstrata.
pub(crate) fn compare_bigint_number(bi: &BigInt, number: f64) -> Option<Ordering> {
    if number.is_nan() {
        return None;
    }
    if number == f64::INFINITY {
        return Some(Ordering::Less);
    }
    if number == f64::NEG_INFINITY {
        return Some(Ordering::Greater);
    }
    let truncated = number.trunc();
    let truncated_bigint = bigint_from_integral_f64(truncated)?;
    match bi.cmp(&truncated_bigint) {
        Ordering::Equal => {
            if number > truncated {
                Some(Ordering::Less)
            } else if number < truncated {
                Some(Ordering::Greater)
            } else {
                Some(Ordering::Equal)
            }
        }
        ordering => Some(ordering),
    }
}

fn bigint_from_integral_f64(number: f64) -> Option<BigInt> {
    if !number.is_finite() || number.fract() != 0.0 {
        return None;
    }
    let text = format!("{number:.0}");
    BigInt::parse_bytes(text.as_bytes(), 10)
}

/// Igualdade abstrata `BigInt == Number`.
pub(crate) fn bigint_equals_number(bi: &BigInt, number: f64) -> bool {
    compare_bigint_number(bi, number) == Some(Ordering::Equal)
}

/// Operação binária entre dois `BigInt`.
pub(crate) fn binary_bigint(op: Op, left: &BigInt, right: &BigInt) -> Result<BigInt, RuntimeError> {
    match op {
        Op::Add => Ok(left + right),
        Op::Sub => Ok(left - right),
        Op::Mul => Ok(left * right),
        Op::Div => {
            if right.sign() == Sign::NoSign {
                return Err(RuntimeError::RangeError("Division by zero".to_string()));
            }
            Ok(left / right)
        }
        Op::Mod => {
            if right.sign() == Sign::NoSign {
                return Err(RuntimeError::RangeError("Division by zero".to_string()));
            }
            Ok(left % right)
        }
        Op::Pow => {
            if right.sign() == Sign::Minus {
                return Err(RuntimeError::RangeError(
                    "Exponent must be positive".to_string(),
                ));
            }
            let exponent = u32::try_from(right).map_err(|_| {
                RuntimeError::RangeError("Maximum BigInt size exceeded".to_string())
            })?;
            Ok(left.pow(exponent))
        }
        Op::BitOr => Ok(left | right),
        Op::BitXor => Ok(left ^ right),
        Op::BitAnd => Ok(left & right),
        Op::Shl => shift_bigint(left, right, false),
        Op::Shr => shift_bigint(left, right, true),
        Op::Ushr => Err(to_error(
            "BigInts have no unsigned right shift, use >> instead",
        )),
        other => Err(RuntimeError::UnsupportedInstruction { pc: 0, op: other }),
    }
}

fn shift_bigint(left: &BigInt, right: &BigInt, right_shift: bool) -> Result<BigInt, RuntimeError> {
    let shl = right_shift == (right.sign() == Sign::Minus);
    let magnitude = right.magnitude().clone();
    let count = u64::try_from(&magnitude)
        .map_err(|_| RuntimeError::RangeError("Maximum BigInt size exceeded".to_string()))?;
    if shl {
        if count > 1 << 24 {
            return Err(RuntimeError::RangeError(
                "Maximum BigInt size exceeded".to_string(),
            ));
        }
        Ok(left << count as usize)
    } else if count > usize::MAX as u64 {
        Ok(if left.sign() == Sign::Minus {
            BigInt::from(-1)
        } else {
            BigInt::from(0)
        })
    } else {
        Ok(left >> count as usize)
    }
}

/// Operação unária sobre `BigInt`.
pub(crate) fn unary_bigint(op: Op, value: &BigInt) -> Result<BigInt, RuntimeError> {
    match op {
        Op::Neg => Ok(-value),
        Op::BitNot => Ok(!value),
        Op::Inc => Ok(value + 1),
        Op::Dec => Ok(value - 1),
        Op::Pos => Err(to_error("Cannot convert a BigInt value to a number")),
        other => Err(RuntimeError::UnsupportedInstruction { pc: 0, op: other }),
    }
}
