//! Opcodes de escopos, nomes, argumentos, chamadas e operadores de objeto.

use atom_bytecode::{Constant, FunctionInfo, Op};
use atom_objects::PropertyKey;
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::env::{self, BindingSnapshot};
use crate::interp::Interpreter;
use crate::object::{
    self, PropertyLookup, alloc_object_with_proto, define_own_data, get_property, has_property,
    is_object_like, set_property,
};
use crate::stack::{INTERNAL_PENDING, INTERNAL_RESERVED};

pub(crate) fn constant_units_of(
    function: &FunctionInfo,
    pc: usize,
    index: u32,
) -> Result<&[u16], RuntimeError> {
    match function.constants.get(index as usize) {
        Some(Constant::String(units)) => Ok(units),
        Some(_) => Err(RuntimeError::TypeError(
            "nome de instrução não é string".to_string(),
        )),
        None => Err(RuntimeError::InvalidConstant { pc, index }),
    }
}

pub(crate) fn register(interp: &Interpreter, pc: usize, raw: u32) -> Result<Value, RuntimeError> {
    let register = raw as u16;
    interp
        .stack
        .top()
        .ok_or_else(|| RuntimeError::MissingFrame)?
        .register(register)
        .ok_or_else(|| RuntimeError::InvalidRegister { pc, register })
}

pub(crate) fn set_acc(interp: &Interpreter, value: Value) -> Result<(), RuntimeError> {
    interp
        .stack
        .top()
        .ok_or_else(|| RuntimeError::MissingFrame)?
        .set_accumulator(value);
    Ok(())
}

pub(crate) fn acc(interp: &Interpreter) -> Result<Value, RuntimeError> {
    Ok(interp
        .stack
        .top()
        .ok_or_else(|| RuntimeError::MissingFrame)?
        .accumulator())
}

pub(crate) fn current_env(interp: &Interpreter) -> Result<CellId, RuntimeError> {
    interp
        .stack
        .top()
        .ok_or_else(|| RuntimeError::MissingFrame)?
        .env()
        .ok_or_else(|| RuntimeError::TypeError("frame sem ambiente léxico".to_string()))
}

pub(crate) fn current_strict(interp: &Interpreter) -> bool {
    interp
        .stack
        .top()
        .map(|frame| frame.function().strict)
        .unwrap_or(false)
}

fn units_text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

pub(crate) enum NameResolution {
    Binding(CellId, BindingSnapshot),
    Object { object: Value, key: PropertyKey },
    Unbound,
}

pub(crate) fn resolve_name(
    interp: &Interpreter,
    units: &[u16],
) -> Result<NameResolution, RuntimeError> {
    let start = current_env(interp)?;
    resolve_name_from(interp, start, units)
}

pub(crate) fn resolve_name_from(
    interp: &Interpreter,
    start: CellId,
    units: &[u16],
) -> Result<NameResolution, RuntimeError> {
    resolve_name_from_scoped(interp, start, units).map(|(resolution, _)| resolution)
}

pub(crate) fn resolve_name_from_scoped(
    interp: &Interpreter,
    start: CellId,
    units: &[u16],
) -> Result<(NameResolution, bool), RuntimeError> {
    let rt = &interp.runtime;
    let mut current = Some(start);
    let mut guard = 0;
    let mut saw_with = false;
    while let Some(env_cell) = current {
        if guard > 4096 {
            break;
        }
        guard += 1;
        let Some(step) = env::step(rt, env_cell, units) else {
            break;
        };
        if let Some(with_object) = step.with_object {
            saw_with = true;
            let key = PropertyKey::from_utf16(units);
            if has_property(rt, with_object, &key) {
                return Ok((
                    NameResolution::Object {
                        object: with_object,
                        key,
                    },
                    saw_with,
                ));
            }
        }
        if let Some(snapshot) = step.binding {
            if !snapshot.initialized {
                return Err(RuntimeError::ReferenceError(format!(
                    "Cannot access '{}' before initialization",
                    units_text(units)
                )));
            }
            return Ok((NameResolution::Binding(env_cell, snapshot), saw_with));
        }
        current = step.parent;
    }
    let key = PropertyKey::from_utf16(units);
    if object::has_property(rt, rt.global_object, &key) {
        return Ok((
            NameResolution::Object {
                object: rt.global_object,
                key,
            },
            saw_with,
        ));
    }
    Ok((NameResolution::Unbound, saw_with))
}

fn lookup_global_ic(interp: &mut Interpreter, ic: Option<crate::ic::GlobalIc>) -> Option<Value> {
    let Some(ic) = ic else {
        interp.runtime.ic_table.global_misses += 1;
        return None;
    };
    if ic.version != interp.runtime.global_version {
        interp.runtime.ic_table.global_misses += 1;
        return None;
    }
    match atom_objects::object_get_slot(
        &interp.runtime.heap,
        interp.runtime.global_object,
        ic.shape,
        ic.slot,
    ) {
        Some(value) => {
            interp.runtime.ic_table.global_hits += 1;
            Some(value)
        }
        None => {
            interp.runtime.ic_table.global_misses += 1;
            None
        }
    }
}

pub(crate) fn cached_global_value(interp: &mut Interpreter, fn_id: u64, pc: u32) -> Option<Value> {
    let ic = interp.runtime.ic_table.get_global_ic(fn_id, pc);
    lookup_global_ic(interp, ic)
}

pub(crate) fn cached_jit_global_value(
    interp: &mut Interpreter,
    fn_id: u64,
    name_index: u32,
) -> Option<Value> {
    let ic = interp.runtime.ic_table.get_jit_global_ic(fn_id, name_index);
    lookup_global_ic(interp, ic)
}

fn build_global_ic(
    interp: &Interpreter,
    object: Value,
    key: &PropertyKey,
) -> Option<crate::ic::GlobalIc> {
    if object != interp.runtime.global_object {
        return None;
    }
    if object::own_getter(&interp.runtime, object, key).is_some() {
        return None;
    }
    let shape = atom_objects::object_shape_id(&interp.runtime.heap, object)?;
    let slot = interp.runtime.shapes.find(shape, key)?;
    Some(crate::ic::GlobalIc {
        version: interp.runtime.global_version,
        shape,
        slot,
    })
}

pub(crate) fn cache_global_resolution(
    interp: &mut Interpreter,
    function: &std::rc::Rc<FunctionInfo>,
    pc: u32,
    object: Value,
    key: &PropertyKey,
) {
    if let Some(ic) = build_global_ic(interp, object, key) {
        interp.runtime.ic_table.update_global_ic(function, pc, ic);
    }
}

pub(crate) fn cache_jit_global_resolution(
    interp: &mut Interpreter,
    function: &std::rc::Rc<FunctionInfo>,
    name_index: u32,
    object: Value,
    key: &PropertyKey,
) {
    if let Some(ic) = build_global_ic(interp, object, key) {
        interp
            .runtime
            .ic_table
            .update_jit_global_ic(function, name_index, ic);
    }
}

/// Lê uma propriedade, invocando o getter quando houver.
pub(crate) fn get_property_value(
    interp: &mut Interpreter,
    object_value: Value,
    key: &PropertyKey,
) -> Result<Value, RuntimeError> {
    if object_value.is_undefined() || object_value.is_null() {
        return Err(RuntimeError::TypeError(format!(
            "Cannot read properties of {}",
            if object_value.is_null() {
                "null"
            } else {
                "undefined"
            }
        )));
    }
    let lookup = get_property(&mut interp.runtime, object_value, key);
    match lookup {
        PropertyLookup::Data(value) => Ok(value),
        PropertyLookup::Getter(getter) => interp.invoke_callable(getter, object_value, &[], false),
        PropertyLookup::Missing => Ok(Value::UNDEFINED),
    }
}

/// Grava uma propriedade, invocando o setter quando houver.
pub(crate) fn set_property_value(
    interp: &mut Interpreter,
    object_value: Value,
    key: &PropertyKey,
    value: Value,
    strict: bool,
) -> Result<(), RuntimeError> {
    if object_value.is_undefined() || object_value.is_null() {
        return Err(RuntimeError::TypeError(format!(
            "Cannot set properties of {}",
            if object_value.is_null() {
                "null"
            } else {
                "undefined"
            }
        )));
    }
    let outcome = set_property(&mut interp.runtime, object_value, key, value, strict)?;
    match outcome {
        object::SetOutcome::Done => {
            set_acc(interp, value)?;
        }
        object::SetOutcome::Setter(setter) => {
            if object::function_info(&interp.runtime, setter).is_some() {
                {
                    let frame = interp
                        .stack
                        .top_mut()
                        .ok_or_else(|| RuntimeError::MissingFrame)?;
                    frame.pending_setter = true;
                    frame.set_internal(INTERNAL_PENDING, value);
                    frame.set_accumulator(value);
                }
                interp.call_value(setter, object_value, &[value], false)?;
            } else {
                let _ = interp.invoke_callable(setter, object_value, &[value], false)?;
                set_acc(interp, value)?;
            }
        }
    }
    Ok(())
}

fn bind_global_property(
    interp: &mut Interpreter,
    units: &[u16],
    value: Value,
) -> Result<(), RuntimeError> {
    let key = PropertyKey::from_utf16(units);
    let global = interp.runtime.global_object;
    define_own_data(&mut interp.runtime, global, &key, value)
}

pub(crate) fn execute(
    interp: &mut Interpreter,
    pc: usize,
    op: Op,
    args: &[u32; 5],
) -> Result<(), RuntimeError> {
    match op {
        Op::LoadName => {
            let function = interp.current_function()?;
            let fn_id = std::rc::Rc::as_ptr(&function) as usize as u64;
            let pc32 = pc as u32;
            if let Some(value) = cached_global_value(interp, fn_id, pc32) {
                return set_acc(interp, value);
            }
            let units = constant_units_of(&function, pc, args[0])?;
            let start = current_env(interp)?;
            let (resolution, saw_with) = resolve_name_from_scoped(interp, start, units)?;
            match resolution {
                NameResolution::Binding(_, snapshot) => set_acc(interp, snapshot.value),
                NameResolution::Object { object, key } => {
                    let value = get_property_value(interp, object, &key)?;
                    if !saw_with && object == interp.runtime.global_object {
                        cache_global_resolution(interp, &function, pc32, object, &key);
                    }
                    set_acc(interp, value)
                }
                NameResolution::Unbound => Err(RuntimeError::ReferenceError(format!(
                    "{} is not defined",
                    units_text(units)
                ))),
            }
        }
        Op::TypeofName => {
            let function = interp.current_function()?;
            let units = constant_units_of(&function, pc, args[0])?;
            let resolution = resolve_name(interp, units)?;
            let value = match resolution {
                NameResolution::Binding(_, snapshot) => snapshot.value,
                NameResolution::Object { object, key } => get_property_value(interp, object, &key)?,
                NameResolution::Unbound => {
                    let text = interp.runtime.intern_ascii("undefined")?;
                    return set_acc(interp, text);
                }
            };
            let text = interp.runtime.typeof_value(value)?;
            set_acc(interp, text)
        }
        Op::StoreName => {
            let function = interp.current_function()?;
            let units = constant_units_of(&function, pc, args[0])?;
            let value = acc(interp)?;
            let strict = current_strict(interp);
            match resolve_name(interp, units)? {
                NameResolution::Binding(env_cell, snapshot) => {
                    if !snapshot.initialized {
                        return Err(RuntimeError::ReferenceError(format!(
                            "Cannot access '{}' before initialization",
                            units_text(units)
                        )));
                    }
                    if !snapshot.mutable {
                        return Err(RuntimeError::TypeError(format!(
                            "Assignment to constant variable '{}'.",
                            units_text(units)
                        )));
                    }
                    env::set_binding_value(&mut interp.runtime, env_cell, units, value)?;
                    if Some(env_cell) == interp.runtime.global_env {
                        bind_global_property(interp, units, value)?;
                    }
                }
                NameResolution::Object { object, key } => {
                    set_property_value(interp, object, &key, value, strict)?;
                }
                NameResolution::Unbound => {
                    if strict {
                        return Err(RuntimeError::ReferenceError(format!(
                            "{} is not defined",
                            units_text(units)
                        )));
                    }
                    let key = PropertyKey::from_utf16(units);
                    let global = interp.runtime.global_object;
                    set_property_value(interp, global, &key, value, false)?;
                }
            }
            Ok(())
        }
        Op::InitName => {
            let function = interp.current_function()?;
            let units = constant_units_of(&function, pc, args[0])?;
            let value = acc(interp)?;
            let env_cell = current_env(interp)?;
            let rt = &interp.runtime;
            if let Some((found_env, _)) = env::find_binding(rt, env_cell, units) {
                let is_global = Some(found_env) == rt.global_env;
                env::set_binding_value(&mut interp.runtime, found_env, units, value)?;
                env::mark_initialized(&mut interp.runtime, found_env, units)?;
                if is_global {
                    bind_global_property(interp, units, value)?;
                }
                return Ok(());
            }
            let var_env = env::var_scope(&interp.runtime, env_cell);
            let is_global = Some(var_env) == interp.runtime.global_env;
            env::declare_binding(&mut interp.runtime, var_env, units, true, true, value)?;
            env::set_binding_value(&mut interp.runtime, var_env, units, value)?;
            if is_global {
                bind_global_property(interp, units, value)?;
            }
            Ok(())
        }
        Op::DeleteName => {
            let function = interp.current_function()?;
            let units = constant_units_of(&function, pc, args[0])?;
            let key = PropertyKey::from_utf16(units);
            match resolve_name(interp, units)? {
                NameResolution::Binding(_, _) => set_acc(interp, Value::FALSE),
                NameResolution::Object { object, key } => {
                    let deleted = object::delete_property(&mut interp.runtime, object, &key)?;
                    set_acc(interp, Value::from_bool(deleted))
                }
                NameResolution::Unbound => {
                    let global = interp.runtime.global_object;
                    let own = object::has_own_property(&interp.runtime, global, &key);
                    if own {
                        let deleted = object::delete_property(&mut interp.runtime, global, &key)?;
                        set_acc(interp, Value::from_bool(deleted))
                    } else {
                        set_acc(interp, Value::TRUE)
                    }
                }
            }
        }
        Op::DeclareVar => {
            let function = interp.current_function()?;
            let units = constant_units_of(&function, pc, args[0])?;
            let env_cell = current_env(interp)?;
            let var_env = env::var_scope(&interp.runtime, env_cell);
            env::declare_binding(
                &mut interp.runtime,
                var_env,
                units,
                true,
                true,
                Value::UNDEFINED,
            )?;
            if Some(var_env) == interp.runtime.global_env {
                let key = PropertyKey::from_utf16(units);
                let global = interp.runtime.global_object;
                let exists = {
                    let rt = &interp.runtime;
                    object::has_own_property(rt, global, &key)
                        || object::has_property(rt, global, &key)
                };
                if !exists {
                    bind_global_property(interp, units, Value::UNDEFINED)?;
                }
            }
            Ok(())
        }
        Op::DeclareLet | Op::DeclareConst => {
            let function = interp.current_function()?;
            let units = constant_units_of(&function, pc, args[0])?;
            let env_cell = current_env(interp)?;
            env::declare_binding(
                &mut interp.runtime,
                env_cell,
                units,
                op == Op::DeclareLet,
                false,
                Value::UNDEFINED,
            )
        }
        Op::PushScope => {
            let parent = current_env(interp)?;
            let new_env = env::create_env(&mut interp.runtime, Some(parent), false, None)?;
            let frame = interp
                .stack
                .top_mut()
                .ok_or_else(|| RuntimeError::MissingFrame)?;
            frame.set_env(Some(new_env));
            frame.scope_depth = frame.scope_depth.saturating_add(1);
            Ok(())
        }
        Op::PushScopeSlots => {
            let parent = current_env(interp)?;
            let key = args[0] as u16;
            let count = args[1] as usize;
            let new_env =
                env::create_env_slots(&mut interp.runtime, Some(parent), false, None, key, count)?;
            let frame = interp
                .stack
                .top_mut()
                .ok_or_else(|| RuntimeError::MissingFrame)?;
            frame.set_env(Some(new_env));
            frame.scope_depth = frame.scope_depth.saturating_add(1);
            Ok(())
        }
        Op::LoadSlot => {
            let key = args[0] as u16;
            let slot = args[1] as u16;
            let start = current_env(interp)?;
            let Some(env_cell) = env::find_slot_env(&interp.runtime, start, key) else {
                return Err(RuntimeError::TypeError(
                    "slot de ambiente nao encontrado".to_string(),
                ));
            };
            let Some(value) = env::slot_get(&interp.runtime, env_cell, slot) else {
                return Err(RuntimeError::TypeError(
                    "slot de ambiente fora da faixa".to_string(),
                ));
            };
            if value.is_empty() {
                let function = interp.current_function()?;
                let units = constant_units_of(&function, pc, args[2])?;
                return Err(RuntimeError::ReferenceError(format!(
                    "Cannot access '{}' before initialization",
                    units_text(units)
                )));
            }
            set_acc(interp, value)
        }
        Op::StoreSlot => {
            let key = args[0] as u16;
            let slot = args[1] as u16;
            let start = current_env(interp)?;
            let value = acc(interp)?;
            let Some(env_cell) = env::find_slot_env(&interp.runtime, start, key) else {
                return Err(RuntimeError::TypeError(
                    "slot de ambiente nao encontrado".to_string(),
                ));
            };
            match env::slot_get(&interp.runtime, env_cell, slot) {
                Some(existing) if !existing.is_empty() => {
                    if !env::slot_set(&mut interp.runtime, env_cell, slot, value) {
                        return Err(RuntimeError::TypeError(
                            "slot de ambiente fora da faixa".to_string(),
                        ));
                    }
                    set_acc(interp, value)
                }
                Some(_) => {
                    let function = interp.current_function()?;
                    let units = constant_units_of(&function, pc, args[2])?;
                    Err(RuntimeError::ReferenceError(format!(
                        "Cannot access '{}' before initialization",
                        units_text(units)
                    )))
                }
                None => Err(RuntimeError::TypeError(
                    "slot de ambiente fora da faixa".to_string(),
                )),
            }
        }
        Op::InitSlot => {
            let key = args[0] as u16;
            let slot = args[1] as u16;
            let start = current_env(interp)?;
            let value = acc(interp)?;
            let Some(env_cell) = env::find_slot_env(&interp.runtime, start, key) else {
                return Err(RuntimeError::TypeError(
                    "slot de ambiente nao encontrado".to_string(),
                ));
            };
            if !env::slot_set(&mut interp.runtime, env_cell, slot, value) {
                return Err(RuntimeError::TypeError(
                    "slot de ambiente fora da faixa".to_string(),
                ));
            }
            set_acc(interp, value)
        }
        Op::PopScope | Op::PopWith => {
            let frame = interp
                .stack
                .top_mut()
                .ok_or_else(|| RuntimeError::MissingFrame)?;
            let current = frame.env();
            let parent = current.and_then(|cell| env::parent_of(&interp.runtime, cell));
            frame.set_env(parent);
            frame.scope_depth = frame.scope_depth.saturating_sub(1);
            Ok(())
        }
        Op::PushWith => {
            let object_value = register(interp, pc, args[0])?;
            if !is_object_like(&interp.runtime, object_value) {
                return Err(RuntimeError::TypeError("with exige um objeto".to_string()));
            }
            let parent = current_env(interp)?;
            let new_env =
                env::create_env(&mut interp.runtime, Some(parent), false, Some(object_value))?;
            let frame = interp
                .stack
                .top_mut()
                .ok_or_else(|| RuntimeError::MissingFrame)?;
            frame.set_env(Some(new_env));
            frame.scope_depth = frame.scope_depth.saturating_add(1);
            Ok(())
        }
        Op::LoadArg => {
            let value = interp.load_argument(args[0])?;
            set_acc(interp, value)
        }
        Op::RestArgs => {
            let value = interp.rest_arguments(args[0])?;
            set_acc(interp, value)
        }
        Op::Call | Op::CallSpread => {
            let function = register(interp, pc, args[0])?;
            let this = register(interp, pc, args[1])?;
            let result = if op == Op::Call {
                let first = args[2] as u16;
                let argc = args[3] as u16;
                // Até 8 argumentos ficam num buffer da pilha nativa (sem alocar).
                if argc <= 8 {
                    let mut buffer = [Value::UNDEFINED; 8];
                    for index in 0..argc {
                        buffer[usize::from(index)] =
                            register(interp, pc, u32::from(first + index))?;
                    }
                    interp.call_value(function, this, &buffer[..usize::from(argc)], false)
                } else {
                    let mut values = Vec::with_capacity(argc as usize);
                    for index in 0..argc {
                        values.push(register(interp, pc, u32::from(first + index))?);
                    }
                    interp.call_value(function, this, &values, false)
                }
            } else {
                let array_value = register(interp, pc, args[2])?;
                let values = collect_array(interp, array_value)?;
                interp.call_value(function, this, &values, false)
            };
            // Os argumentos já estão nos registradores do frame chamador, que
            // continuam enraizados durante a chamada (A.5: sem pin por arg).
            result
        }
        Op::Construct | Op::ConstructSpread => {
            let function = register(interp, pc, args[0])?;
            let values = if op == Op::Construct {
                let first = args[1] as u16;
                let argc = args[2] as u16;
                let mut values = Vec::with_capacity(argc as usize);
                for index in 0..argc {
                    values.push(register(interp, pc, u32::from(first + index))?);
                }
                values
            } else {
                let array_value = register(interp, pc, args[1])?;
                collect_array(interp, array_value)?
            };
            let result = interp.call_value(function, Value::UNDEFINED, &values, true);
            result
        }
        Op::SuperCall | Op::SuperCallSpread => {
            let array_value = register(interp, pc, args[0])?;
            let values = collect_array(interp, array_value)?;
            super_call(interp, &values)
        }
        Op::In => {
            let left = register(interp, pc, args[0])?;
            let right = acc(interp)?;
            let key = object::to_property_key(&mut interp.runtime, left)?;
            if !is_object_like(&interp.runtime, right)
                && !interp.runtime.is_function(right)
                && !interp.runtime.is_string(right)
            {
                return Err(RuntimeError::TypeError(
                    "operador 'in' exige objeto".to_string(),
                ));
            }
            let result = has_property(&interp.runtime, right, &key);
            set_acc(interp, Value::from_bool(result))
        }
        Op::Instanceof => {
            let left = register(interp, pc, args[0])?;
            let right = acc(interp)?;
            if !object::is_callable(&interp.runtime, right) {
                return Err(RuntimeError::TypeError(
                    "Instanceof exige função à direita".to_string(),
                ));
            }
            let proto_key = PropertyKey::from_utf8("prototype");
            let prototype = get_property_value(interp, right, &proto_key)?;
            let mut result = false;
            if is_object_like(&interp.runtime, left) || interp.runtime.is_function(left) {
                let mut current = object::get_proto(&interp.runtime, left);
                for _ in 0..128 {
                    if !is_object_like(&interp.runtime, current)
                        && !interp.runtime.is_function(current)
                    {
                        break;
                    }
                    if current.as_cell().is_some() && current.as_cell() == prototype.as_cell() {
                        result = true;
                        break;
                    }
                    current = object::get_proto(&interp.runtime, current);
                }
            }
            set_acc(interp, Value::from_bool(result))
        }
        other => crate::vm_objects::execute(interp, pc, other, args),
    }
}

/// Coleta os elementos de um array em um vetor Rust (buracos viram `undefined`).
pub(crate) fn collect_array(
    interp: &mut Interpreter,
    array_value: Value,
) -> Result<Vec<Value>, RuntimeError> {
    if !interp.runtime.is_array(array_value) {
        return Err(RuntimeError::TypeError("valor não é um array".to_string()));
    }
    let length = atom_objects::array_length(&interp.runtime.heap, array_value).unwrap_or(0);
    let mut values = Vec::with_capacity(length as usize);
    for index in 0..length {
        values.push(
            atom_objects::array_get(&interp.runtime.heap, array_value, index)
                .unwrap_or(Value::UNDEFINED),
        );
    }
    Ok(values)
}

fn super_call(interp: &mut Interpreter, values: &[Value]) -> Result<(), RuntimeError> {
    let (callee, new_target, current_this) = {
        let frame = interp
            .stack
            .top()
            .ok_or_else(|| RuntimeError::MissingFrame)?;
        (frame.callee(), frame.new_target(), frame.this())
    };
    if !current_this.is_empty() && callee.is_undefined() {
        return Err(RuntimeError::ReferenceError(
            "super() fora de construtor".to_string(),
        ));
    }
    let super_ctor = object::get_proto(&interp.runtime, callee);
    if !object::is_callable(&interp.runtime, super_ctor) {
        return Err(RuntimeError::TypeError(
            "super() não encontrou construtor base".to_string(),
        ));
    }
    let values_guards: Vec<_> = values
        .iter()
        .map(|value| interp.runtime.roots.pin(*value))
        .collect();
    let result: Result<(), RuntimeError> = (|| {
        if object::native_id(&interp.runtime, super_ctor).is_some()
            || object::host_native_id(&interp.runtime, super_ctor).is_some()
        {
            let value = interp.invoke_callable(super_ctor, Value::UNDEFINED, values, true)?;
            let frame = interp
                .stack
                .top()
                .ok_or_else(|| RuntimeError::MissingFrame)?;
            frame.set_this(value);
            set_acc(interp, value)?;
            return Ok(());
        }
        let Some(info) = object::function_info(&interp.runtime, super_ctor) else {
            return Err(RuntimeError::TypeError(
                "super não é construtor".to_string(),
            ));
        };
        let proto_key = PropertyKey::from_utf8("prototype");
        let proto = get_property_value(interp, new_target, &proto_key)?;
        let proto = if is_object_like(&interp.runtime, proto) {
            proto
        } else {
            interp.runtime.intrinsics.object_proto
        };
        let this_object = alloc_object_with_proto(&mut interp.runtime, proto)?;
        let this_guard = interp.runtime.roots.pin(this_object);
        {
            let frame = interp
                .stack
                .top_mut()
                .ok_or_else(|| RuntimeError::MissingFrame)?;
            frame.pending_super = true;
            frame.set_internal(INTERNAL_RESERVED, this_object);
        }
        interp.push_js_call(
            super_ctor,
            info,
            this_object,
            values,
            true,
            new_target,
            None,
        )?;
        drop(this_guard);
        Ok(())
    })();
    drop(values_guards);
    result
}
