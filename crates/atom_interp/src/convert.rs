//! Coerções ECMAScript sobre valores primitivos e células de string (BC-03).
//!
//! ToPrimitive cobre strings e, nesta fase, objetos/arrays sem métodos
//! definidos pelo usuário (`"[object Object]"` e `join(",")`). Quando as
//! funções existirem, estes caminhos passam a chamar `valueOf`/`toString` reais.

use atom_objects::{array_get, array_length};
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::number::{number_to_string, parse_string_number};
use crate::runtime::Runtime;

/// Dica de `ToPrimitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hint {
    Default,
    Number,
    String,
}

pub(crate) fn to_boolean_value(rt: &Runtime, value: Value) -> bool {
    if value.is_undefined() || value.is_null() || value == Value::FALSE || value.is_empty() {
        return false;
    }
    if value == Value::TRUE {
        return true;
    }
    if value.is_number() {
        let number = value.as_f64().unwrap_or(f64::NAN);
        return number != 0.0 && !number.is_nan();
    }
    if rt.is_string(value) {
        return rt.string_len(value).is_some_and(|len| len > 0);
    }
    true
}

pub(crate) fn to_primitive_value(
    rt: &mut Runtime,
    value: Value,
    _hint: Hint,
) -> Result<Value, RuntimeError> {
    if !value.is_cell() {
        if value.is_empty() {
            return Err(RuntimeError::TypeError(
                "valor interno <empty> não pode ser convertido".to_string(),
            ));
        }
        return Ok(value);
    }
    if rt.is_string(value) {
        return Ok(value);
    }
    if rt.is_array(value) {
        let units = rt.array_join(value)?;
        return rt.alloc_units(&units);
    }
    if rt.is_object(value) {
        return rt.alloc_text("[object Object]");
    }
    Err(RuntimeError::TypeError(
        "célula desconhecida em ToPrimitive".to_string(),
    ))
}

pub(crate) fn to_number_value(rt: &mut Runtime, value: Value) -> Result<f64, RuntimeError> {
    if value.is_number() {
        return value
            .as_f64()
            .map_err(|_| RuntimeError::TypeError("valor numérico inválido".to_string()));
    }
    if value.is_undefined() {
        return Ok(f64::NAN);
    }
    if value.is_null() {
        return Ok(0.0);
    }
    if value == Value::TRUE {
        return Ok(1.0);
    }
    if value == Value::FALSE {
        return Ok(0.0);
    }
    if rt.is_string(value) {
        let units = rt.units(value)?;
        return Ok(parse_string_number(&units));
    }
    if rt.is_function(value) {
        return Ok(f64::NAN);
    }
    if rt.is_object_like(value) {
        let primitive = rt.coerce_primitive(value, Hint::Number)?;
        let guard = rt.pin(primitive);
        let result = rt.coerce_number(primitive);
        drop(guard);
        return result;
    }
    Err(RuntimeError::TypeError(
        "valor não pode ser convertido para número".to_string(),
    ))
}

pub(crate) fn to_string_value(rt: &mut Runtime, value: Value) -> Result<Value, RuntimeError> {
    if rt.is_string(value) {
        return Ok(value);
    }
    if value.is_number() {
        let number = value
            .as_f64()
            .map_err(|_| RuntimeError::TypeError("valor numérico inválido".to_string()))?;
        let text = number_to_string(number);
        return rt.alloc_text(&text);
    }
    if value.is_undefined() {
        return rt.alloc_text("undefined");
    }
    if value.is_null() {
        return rt.alloc_text("null");
    }
    if value == Value::TRUE {
        return rt.alloc_text("true");
    }
    if value == Value::FALSE {
        return rt.alloc_text("false");
    }
    if rt.is_function(value) {
        return rt.alloc_text("function () { [bytecode] }");
    }
    if rt.is_object_like(value) {
        let primitive = rt.coerce_primitive(value, Hint::String)?;
        let guard = rt.pin(primitive);
        let result = rt.coerce_string(primitive);
        drop(guard);
        return result;
    }
    Err(RuntimeError::TypeError(
        "valor não pode ser convertido para string".to_string(),
    ))
}

pub(crate) fn to_property_key_value(rt: &mut Runtime, value: Value) -> Result<Value, RuntimeError> {
    let primitive = rt.coerce_primitive(value, Hint::String)?;
    let guard = rt.pin(primitive);
    let result = if rt.is_string(primitive) {
        Ok(primitive)
    } else {
        rt.coerce_string(primitive)
    };
    drop(guard);
    result
}

pub(crate) fn typeof_value(rt: &mut Runtime, value: Value) -> Result<Value, RuntimeError> {
    let name = if value.is_undefined() {
        "undefined"
    } else if value.is_null() {
        "object"
    } else if value.is_boolean() {
        "boolean"
    } else if value.is_number() {
        "number"
    } else if rt.is_string(value) {
        "string"
    } else if rt.is_function(value) {
        "function"
    } else if rt.is_object_like(value) {
        "object"
    } else {
        return Err(RuntimeError::TypeError(
            "valor sem tipo JavaScript válido".to_string(),
        ));
    };
    rt.intern_ascii(name)
}

struct JoinFrame {
    array: Value,
    index: u32,
    length: u32,
}

fn append_element_units(
    rt: &Runtime,
    value: Value,
    out: &mut Vec<u16>,
) -> Result<(), RuntimeError> {
    if rt.is_string(value) {
        let units = rt.units(value)?;
        out.extend_from_slice(&units);
        return Ok(());
    }
    if value.is_number() {
        let number = value.as_f64().unwrap_or(f64::NAN);
        out.extend(number_to_string(number).encode_utf16());
        return Ok(());
    }
    if value == Value::TRUE {
        out.extend("true".encode_utf16());
        return Ok(());
    }
    if value == Value::FALSE {
        out.extend("false".encode_utf16());
        return Ok(());
    }
    if rt.is_object(value) {
        out.extend("[object Object]".encode_utf16());
        return Ok(());
    }
    Err(RuntimeError::TypeError(
        "elemento de array não pode ser convertido para string".to_string(),
    ))
}

impl Runtime {
    /// Junta os elementos de um array com `,` para `ToString`/`ToPrimitive`.
    pub(crate) fn join_array_units(&self, array: Value) -> Result<Vec<u16>, RuntimeError> {
        let root = array
            .as_cell()
            .ok_or_else(|| RuntimeError::TypeError("array inválido".to_string()))?;
        let length = array_length(self.heap(), array)
            .ok_or_else(|| RuntimeError::TypeError("valor não é array".to_string()))?;
        let mut out = Vec::new();
        let mut stack = vec![JoinFrame {
            array,
            index: 0,
            length,
        }];
        let mut active: Vec<CellId> = vec![root];
        while let Some(top) = stack.last() {
            let (current, index, frame_length) = (top.array, top.index, top.length);
            if index >= frame_length {
                stack.pop();
                active.pop();
                continue;
            }
            if let Some(top) = stack.last_mut() {
                top.index += 1;
            }
            if index > 0 {
                out.push(u16::from(b','));
            }
            let Some(element) = array_get(self.heap(), current, index) else {
                continue;
            };
            if element.is_undefined() || element.is_null() {
                continue;
            }
            if self.is_array(element) {
                let Some(cell) = element.as_cell() else {
                    continue;
                };
                if active.contains(&cell) {
                    continue;
                }
                let child_len = array_length(self.heap(), element).unwrap_or(0);
                active.push(cell);
                stack.push(JoinFrame {
                    array: element,
                    index: 0,
                    length: child_len,
                });
                continue;
            }
            append_element_units(self, element, &mut out)?;
        }
        Ok(out)
    }
}
