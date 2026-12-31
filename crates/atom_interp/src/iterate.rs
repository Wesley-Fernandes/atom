//! Protocolo de iteradores: `GetIterator`, `IteratorNext`, `IteratorClose`,
//! `IteratorRest` e coleta de iteráveis.

use atom_bytecode::Op;
use atom_objects::{BuiltinIterable, HeapCell, PropertyKey};
use atom_value::Value;

use crate::RuntimeError;
use crate::interp::Interpreter;
use crate::object::{
    alloc_array_value, alloc_object_value, get_property, hidden_get, hidden_set, is_object_like,
};
use crate::vm_ops::{get_property_value, register, set_acc};

const KIND_ARRAY: i32 = 1;
const KIND_STRING: i32 = 2;
const KIND_NEXT: i32 = 3;

fn create_iterator(
    interp: &mut Interpreter,
    source: Value,
    kind: i32,
) -> Result<Value, RuntimeError> {
    let rt = &mut interp.runtime;
    let object = alloc_object_value(rt)?;
    let guard = rt.roots.pin(object);
    let source_guard = rt.roots.pin(source);
    hidden_set(rt, object, "iter_kind", Value::from_i32(kind))?;
    hidden_set(rt, object, "iter_src", source)?;
    hidden_set(rt, object, "iter_idx", Value::from_i32(0))?;
    drop(source_guard);
    drop(guard);
    Ok(object)
}

fn builtin_iterable_snapshot(
    rt: &crate::runtime::Runtime,
    value: Value,
) -> Option<BuiltinIterable> {
    let cell = value.as_cell()?;
    match rt.heap.get(cell).map(|cell| cell.data()) {
        Some(HeapCell::Builtin(payload)) => payload.iterable_snapshot(),
        _ => None,
    }
}

fn snapshot_to_array(
    interp: &mut Interpreter,
    snapshot: BuiltinIterable,
) -> Result<Value, RuntimeError> {
    let rt = &mut interp.runtime;
    let array = alloc_array_value(rt)?;
    let array_guard = rt.roots.pin(array);
    match snapshot {
        BuiltinIterable::Values(values) => {
            for (index, value) in values.into_iter().enumerate() {
                let value_guard = rt.roots.pin(value);
                atom_objects::array_set(&mut rt.heap, array, index as u32, value)?;
                drop(value_guard);
            }
        }
        BuiltinIterable::Entries(entries) => {
            for (index, (key, value)) in entries.into_iter().enumerate() {
                let key_guard = rt.roots.pin(key);
                let value_guard = rt.roots.pin(value);
                let pair = alloc_array_value(rt)?;
                let pair_guard = rt.roots.pin(pair);
                atom_objects::array_set(&mut rt.heap, pair, 0, key)?;
                atom_objects::array_set(&mut rt.heap, pair, 1, value)?;
                atom_objects::array_set(&mut rt.heap, array, index as u32, pair)?;
                drop(pair_guard);
                drop(value_guard);
                drop(key_guard);
            }
        }
    }
    drop(array_guard);
    Ok(array)
}

/// Obtém um iterador para `source` (arrays, strings, geradores, Map/Set e objetos com `next`).
pub(crate) fn get_iterator(interp: &mut Interpreter, source: Value) -> Result<Value, RuntimeError> {
    if source.is_null() || source.is_undefined() {
        return Err(RuntimeError::TypeError(format!(
            "{} não é iterável",
            if source.is_null() {
                "null"
            } else {
                "undefined"
            }
        )));
    }
    if interp.runtime.is_array(source) {
        return create_iterator(interp, source, KIND_ARRAY);
    }
    if interp.runtime.is_string(source) {
        return create_iterator(interp, source, KIND_STRING);
    }
    if hidden_get(&interp.runtime, source, "gen") == Some(Value::TRUE) {
        return create_iterator(interp, source, KIND_NEXT);
    }
    if let Some(snapshot) = builtin_iterable_snapshot(&interp.runtime, source) {
        let array = snapshot_to_array(interp, snapshot)?;
        let array_guard = interp.runtime.roots.pin(array);
        let iterator = create_iterator(interp, array, KIND_ARRAY)?;
        drop(array_guard);
        return Ok(iterator);
    }
    if is_object_like(&interp.runtime, source) {
        let next_key = PropertyKey::from_utf8("next");
        let next = get_property_value(interp, source, &next_key)?;
        if crate::object::is_callable(&interp.runtime, next) {
            return create_iterator(interp, source, KIND_NEXT);
        }
    }
    Err(RuntimeError::TypeError("valor não é iterável".to_string()))
}

impl Interpreter {
    /// Avança um iterador; devolve `Some(value)` ou `None` quando termina.
    pub(crate) fn iterator_step(&mut self, iterator: Value) -> Result<Option<Value>, RuntimeError> {
        if iterator.is_null() || iterator.is_undefined() || !is_object_like(&self.runtime, iterator)
        {
            return Err(RuntimeError::TypeError("iterador inválido".to_string()));
        }
        let kind = hidden_get(&self.runtime, iterator, "iter_kind")
            .and_then(|value| value.as_int32())
            .unwrap_or(0);
        let index = hidden_get(&self.runtime, iterator, "iter_idx")
            .and_then(|value| value.as_int32())
            .unwrap_or(0)
            .max(0) as u32;
        match kind {
            KIND_ARRAY => {
                let source = hidden_get(&self.runtime, iterator, "iter_src")
                    .ok_or_else(|| RuntimeError::TypeError("iterador inválido".to_string()))?;
                if !self.runtime.is_array(source) {
                    return Ok(None);
                }
                let length = atom_objects::array_length(&self.runtime.heap, source).unwrap_or(0);
                if index >= length {
                    return Ok(None);
                }
                hidden_set(
                    &mut self.runtime,
                    iterator,
                    "iter_idx",
                    Value::from_i32((index + 1) as i32),
                )?;
                Ok(Some(
                    atom_objects::array_get(&self.runtime.heap, source, index)
                        .unwrap_or(Value::UNDEFINED),
                ))
            }
            KIND_STRING => {
                let source = hidden_get(&self.runtime, iterator, "iter_src")
                    .ok_or_else(|| RuntimeError::TypeError("iterador inválido".to_string()))?;
                let length = self.runtime.string_len(source).unwrap_or(0);
                let position = index as usize;
                if position >= length {
                    return Ok(None);
                }
                let Some(code_unit) = self.runtime.string_unit_at(source, position) else {
                    return Ok(None);
                };
                let value = self.runtime.alloc_units(&[code_unit])?;
                hidden_set(
                    &mut self.runtime,
                    iterator,
                    "iter_idx",
                    Value::from_i32((position + 1) as i32),
                )?;
                Ok(Some(value))
            }
            KIND_NEXT => {
                let source = hidden_get(&self.runtime, iterator, "iter_src")
                    .ok_or_else(|| RuntimeError::TypeError("iterador inválido".to_string()))?;
                let next_key = PropertyKey::from_utf8("next");
                let next = get_property_value(self, source, &next_key)?;
                if !crate::object::is_callable(&self.runtime, next) {
                    return Err(RuntimeError::TypeError(
                        "iterador sem método next".to_string(),
                    ));
                }
                let next_guard = self.runtime.roots.pin(next);
                let source_guard = self.runtime.roots.pin(source);
                let result = self.invoke_callable(next, source, &[], false);
                drop(source_guard);
                drop(next_guard);
                let result = result?;
                if !is_object_like(&self.runtime, result) && !self.runtime.is_function(result) {
                    return Err(RuntimeError::TypeError(
                        "resultado de iterador não é objeto".to_string(),
                    ));
                }
                let result_guard = self.runtime.roots.pin(result);
                let done_key = PropertyKey::from_utf8("done");
                let done_value = get_property_value(self, result, &done_key)?;
                if self.runtime.coerce_boolean(done_value) {
                    drop(result_guard);
                    return Ok(None);
                }
                let value_key = PropertyKey::from_utf8("value");
                let value = get_property_value(self, result, &value_key)?;
                drop(result_guard);
                Ok(Some(value))
            }
            _ => Err(RuntimeError::TypeError("iterador inválido".to_string())),
        }
    }

    /// Fecha um iterador chamando `return()` quando existir.
    pub(crate) fn iterator_close(&mut self, iterator: Value) -> Result<(), RuntimeError> {
        if iterator.is_null() || iterator.is_undefined() || !is_object_like(&self.runtime, iterator)
        {
            return Ok(());
        }
        let kind = hidden_get(&self.runtime, iterator, "iter_kind")
            .and_then(|value| value.as_int32())
            .unwrap_or(0);
        if kind != KIND_NEXT {
            return Ok(());
        }
        let source = match hidden_get(&self.runtime, iterator, "iter_src") {
            Some(value) => value,
            None => iterator,
        };
        let return_key = PropertyKey::from_utf8("return");
        let method = match get_property(&mut self.runtime, source, &return_key) {
            crate::object::PropertyLookup::Data(value) => value,
            crate::object::PropertyLookup::Getter(getter) => {
                self.invoke_callable(getter, source, &[], false)?
            }
            crate::object::PropertyLookup::Missing => return Ok(()),
        };
        if crate::object::is_callable(&self.runtime, method) {
            let guard = self.runtime.roots.pin(method);
            let source_guard = self.runtime.roots.pin(source);
            let result = self.invoke_callable(method, source, &[], false);
            drop(source_guard);
            drop(guard);
            result?;
        }
        Ok(())
    }
}

/// Coleta todos os valores de um iterável em um vetor Rust.
pub(crate) fn collect_iterable(
    interp: &mut Interpreter,
    source: Value,
) -> Result<Vec<Value>, RuntimeError> {
    let iterator = get_iterator(interp, source)?;
    let guard = interp.runtime.roots.pin(iterator);
    let mut values = Vec::new();
    while let Some(value) = interp.iterator_step(iterator)? {
        let value_guard = interp.runtime.roots.pin(value);
        values.push(value);
        drop(value_guard);
    }
    drop(guard);
    Ok(values)
}

pub(crate) fn execute(
    interp: &mut Interpreter,
    pc: usize,
    op: Op,
    args: &[u32; 5],
) -> Result<(), RuntimeError> {
    match op {
        Op::GetIterator => {
            let source = register(interp, pc, args[0])?;
            let iterator = get_iterator(interp, source)?;
            let iterator_register = args[1] as u16;
            let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
            if !frame.set_register(iterator_register, iterator) {
                return Err(RuntimeError::InvalidRegister {
                    pc,
                    register: iterator_register,
                });
            }
            Ok(())
        }
        Op::IteratorNext => {
            let iterator = register(interp, pc, args[0])?;
            let target = args[2] as usize;
            let next = interp.iterator_step(iterator)?;
            match next {
                Some(value) => {
                    let value_register = args[1] as u16;
                    let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
                    if !frame.set_register(value_register, value) {
                        return Err(RuntimeError::InvalidRegister {
                            pc,
                            register: value_register,
                        });
                    }
                    set_acc(interp, value)
                }
                None => {
                    let code_len = interp
                        .stack
                        .top()
                        .ok_or(RuntimeError::MissingFrame)?
                        .function()
                        .code
                        .len();
                    if target > code_len {
                        return Err(RuntimeError::InvalidBytecode(format!(
                            "IteratorNext salta para {target} fora do código"
                        )));
                    }
                    let frame = interp.stack.top_mut().ok_or(RuntimeError::MissingFrame)?;
                    frame.set_pc(target);
                    Ok(())
                }
            }
        }
        Op::IteratorClose => {
            let iterator = register(interp, pc, args[0])?;
            interp.iterator_close(iterator)
        }
        Op::IteratorRest => {
            let iterator = register(interp, pc, args[0])?;
            let mut values = Vec::new();
            while let Some(value) = interp.iterator_step(iterator)? {
                let guard = interp.runtime.roots.pin(value);
                values.push(value);
                drop(guard);
            }
            let array = alloc_array_value(&mut interp.runtime)?;
            let guard = interp.runtime.roots.pin(array);
            for (index, value) in values.iter().enumerate() {
                atom_objects::array_set(&mut interp.runtime.heap, array, index as u32, *value)?;
            }
            let target = args[1] as u16;
            let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
            if !frame.set_register(target, array) {
                return Err(RuntimeError::InvalidRegister {
                    pc,
                    register: target,
                });
            }
            drop(guard);
            set_acc(interp, array)
        }
        _ => Err(RuntimeError::UnsupportedInstruction { pc, op }),
    }
}
