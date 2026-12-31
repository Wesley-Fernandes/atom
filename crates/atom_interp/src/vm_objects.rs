//! Opcodes de objetos, arrays, propriedades, protótipos e acessores.

use std::rc::Rc;

use atom_bytecode::{Constant, Op};
use atom_objects::PropertyKey;
use atom_value::Value;

use crate::RuntimeError;
use crate::interp::Interpreter;
use crate::object::{
    self, alloc_array_value, alloc_object_value, define_accessor, define_own_data, delete_property,
    get_proto, is_object_like, own_keys, set_proto,
};
use crate::vm_ops::{
    acc, collect_array, current_strict, get_property_value, register, set_acc, set_property_value,
};

fn key_from_const(
    interp: &Interpreter,
    pc: usize,
    index: u32,
) -> Result<PropertyKey, RuntimeError> {
    Ok(PropertyKey::from_utf16(key_units_from_const(
        interp, pc, index,
    )?))
}

fn key_units_from_const(
    interp: &Interpreter,
    pc: usize,
    index: u32,
) -> Result<&[u16], RuntimeError> {
    let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
    match frame.function().constants.get(index as usize) {
        Some(Constant::String(units)) => Ok(units),
        Some(_) => Err(RuntimeError::TypeError(
            "chave de propriedade não é string".to_string(),
        )),
        None => Err(RuntimeError::InvalidConstant { pc, index }),
    }
}

fn cacheable_shape(interp: &Interpreter, object: Value) -> Option<atom_objects::ShapeId> {
    let shape = atom_objects::object_shape_id(&interp.runtime.heap, object)?;
    (!interp.runtime.shapes.has_accessors(shape)).then_some(shape)
}

fn to_key(interp: &mut Interpreter, value: Value) -> Result<PropertyKey, RuntimeError> {
    object::to_property_key(&mut interp.runtime, value)
}

pub(crate) fn execute(
    interp: &mut Interpreter,
    pc: usize,
    op: Op,
    args: &[u32; 5],
) -> Result<(), RuntimeError> {
    match op {
        Op::NewObject => {
            let value = alloc_object_value(&mut interp.runtime)?;
            set_acc(interp, value)
        }
        Op::NewArray => {
            let value = alloc_array_value(&mut interp.runtime)?;
            set_acc(interp, value)
        }
        Op::ArrayAppend => {
            let array = register(interp, pc, args[0])?;
            let value = acc(interp)?;
            if !interp.runtime.is_array(array) {
                return Err(RuntimeError::TypeError(
                    "ArrayAppend exige array".to_string(),
                ));
            }
            let length = atom_objects::array_length(&interp.runtime.heap, array).unwrap_or(0);
            atom_objects::array_set(&mut interp.runtime.heap, array, length, value)?;
            Ok(())
        }
        Op::ArrayAppendHole => {
            let array = register(interp, pc, args[0])?;
            if !interp.runtime.is_array(array) {
                return Err(RuntimeError::TypeError(
                    "ArrayAppendHole exige array".to_string(),
                ));
            }
            let length = atom_objects::array_length(&interp.runtime.heap, array).unwrap_or(0);
            atom_objects::array_set_length(&mut interp.runtime.heap, array, length + 1)?;
            Ok(())
        }
        Op::ArraySetLength => {
            let array = register(interp, pc, args[0])?;
            if !interp.runtime.is_array(array) {
                return Err(RuntimeError::TypeError(
                    "ArraySetLength exige array".to_string(),
                ));
            }
            atom_objects::array_set_length(&mut interp.runtime.heap, array, args[1])?;
            Ok(())
        }
        Op::ArraySpread => {
            let array = register(interp, pc, args[0])?;
            let source = register(interp, pc, args[1])?;
            let values = spread_values(interp, source)?;
            if !interp.runtime.is_array(array) {
                return Err(RuntimeError::TypeError(
                    "ArraySpread exige array".to_string(),
                ));
            }
            let guards: Vec<_> = values
                .iter()
                .map(|value| interp.runtime.roots.pin(*value))
                .collect();
            for value in &values {
                let length = atom_objects::array_length(&interp.runtime.heap, array).unwrap_or(0);
                atom_objects::array_set(&mut interp.runtime.heap, array, length, *value)?;
            }
            drop(guards);
            Ok(())
        }
        Op::ObjectSpread => {
            let target = register(interp, pc, args[0])?;
            let source = register(interp, pc, args[1])?;
            if !is_object_like(&interp.runtime, target) {
                return Err(RuntimeError::TypeError(
                    "ObjectSpread exige objeto".to_string(),
                ));
            }
            if is_object_like(&interp.runtime, source) || interp.runtime.is_string(source) {
                let keys = own_keys(&mut interp.runtime, source)?;
                let is_string = interp.runtime.is_string(source);
                for key in keys {
                    if is_string
                        && key.as_utf16()
                            == "length".encode_utf16().collect::<Vec<u16>>().as_slice()
                    {
                        continue;
                    }
                    let value = get_property_value(interp, source, &key)?;
                    define_own_data(&mut interp.runtime, target, &key, value)?;
                }
            }
            Ok(())
        }
        Op::ObjectRest => {
            let source = register(interp, pc, args[0])?;
            let excluded = register(interp, pc, args[1])?;
            let excluded_keys = if interp.runtime.is_array(excluded) {
                collect_array(interp, excluded)?
            } else {
                Vec::new()
            };
            let mut excluded_units: Vec<Vec<u16>> = Vec::new();
            for value in excluded_keys {
                let key = to_key(interp, value)?;
                excluded_units.push(key.as_utf16().to_vec());
            }
            let result = alloc_object_value(&mut interp.runtime)?;
            let guard = interp.runtime.roots.pin(result);
            if is_object_like(&interp.runtime, source) || interp.runtime.is_string(source) {
                let keys = own_keys(&mut interp.runtime, source)?;
                let is_string = interp.runtime.is_string(source);
                for key in keys {
                    let units = key.as_utf16().to_vec();
                    if excluded_units.contains(&units) {
                        continue;
                    }
                    if is_string && units == "length".encode_utf16().collect::<Vec<u16>>() {
                        continue;
                    }
                    let value = get_property_value(interp, source, &key)?;
                    define_own_data(&mut interp.runtime, result, &key, value)?;
                }
            }
            drop(guard);
            set_acc(interp, result)
        }
        Op::ForInKeys => {
            let source = register(interp, pc, args[0])?;
            let target = register(interp, pc, args[1])?;
            if !interp.runtime.is_array(target) {
                return Err(RuntimeError::TypeError("ForInKeys exige array".to_string()));
            }
            let keys = enumerable_keys(interp, source)?;
            for key in keys {
                let value = interp.runtime.intern_units(key.as_utf16())?;
                let guard = interp.runtime.roots.pin(value);
                let length = atom_objects::array_length(&interp.runtime.heap, target).unwrap_or(0);
                atom_objects::array_set(&mut interp.runtime.heap, target, length, value)?;
                drop(guard);
            }
            Ok(())
        }
        Op::GetProp => {
            let object_value = register(interp, pc, args[0])?;
            let function_ptr = {
                let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
                Rc::as_ptr(frame.function()) as usize as u64
            };
            let feedback_slot = args[2] as u16;
            // O IC só guarda shapes sem acessores (validado na inserção); no
            // hit basta comparar a shape e ler o slot direto.
            if let Some(shape) = atom_objects::object_shape_id(&interp.runtime.heap, object_value)
                && let Some(slot) =
                    interp
                        .runtime
                        .ic_table
                        .lookup_prop(function_ptr, feedback_slot, shape)
                && let Some(value) =
                    atom_objects::object_get_slot(&interp.runtime.heap, object_value, shape, slot)
            {
                interp.runtime.ic_table.prop_hits += 1;
                return set_acc(interp, value);
            }
            interp.runtime.ic_table.prop_misses += 1;
            let function = interp
                .stack
                .top()
                .ok_or(RuntimeError::MissingFrame)?
                .function()
                .clone();
            let units = match function.constants.get(args[1] as usize) {
                Some(Constant::String(units)) => units.as_slice(),
                Some(_) => {
                    return Err(RuntimeError::TypeError(
                        "chave de propriedade não é string".to_string(),
                    ));
                }
                None => {
                    return Err(RuntimeError::InvalidConstant { pc, index: args[1] });
                }
            };
            let key = PropertyKey::from_utf16(units);
            let value = get_property_value(interp, object_value, &key)?;
            if let Some(shape) = cacheable_shape(interp, object_value)
                && let Some(slot) = interp.runtime.shapes.find_units(shape, units)
                && atom_objects::object_get_slot(&interp.runtime.heap, object_value, shape, slot)
                    .is_some()
            {
                interp
                    .runtime
                    .ic_table
                    .update_prop_ic(&function, feedback_slot, shape, slot);
            }
            set_acc(interp, value)
        }
        Op::SetProp => {
            let object_value = register(interp, pc, args[0])?;
            let value = acc(interp)?;
            let function_ptr = {
                let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
                Rc::as_ptr(frame.function()) as usize as u64
            };
            let feedback_slot = args[2] as u16;
            if let Some(shape) = atom_objects::object_shape_id(&interp.runtime.heap, object_value)
                && let Some(slot) =
                    interp
                        .runtime
                        .ic_table
                        .lookup_prop(function_ptr, feedback_slot, shape)
                && atom_objects::object_set_slot(
                    &mut interp.runtime.heap,
                    object_value,
                    shape,
                    slot,
                    value,
                )
            {
                interp.runtime.ic_table.prop_hits += 1;
                return set_acc(interp, value);
            }
            interp.runtime.ic_table.prop_misses += 1;
            let function = interp
                .stack
                .top()
                .ok_or(RuntimeError::MissingFrame)?
                .function()
                .clone();
            let units = match function.constants.get(args[1] as usize) {
                Some(Constant::String(units)) => units.as_slice(),
                Some(_) => {
                    return Err(RuntimeError::TypeError(
                        "chave de propriedade não é string".to_string(),
                    ));
                }
                None => {
                    return Err(RuntimeError::InvalidConstant { pc, index: args[1] });
                }
            };
            let key = PropertyKey::from_utf16(units);
            let strict = current_strict(interp);
            set_property_value(interp, object_value, &key, value, strict)?;
            if let Some(shape) = cacheable_shape(interp, object_value)
                && let Some(slot) = interp.runtime.shapes.find_units(shape, units)
                && atom_objects::object_get_slot(&interp.runtime.heap, object_value, shape, slot)
                    .is_some()
            {
                interp
                    .runtime
                    .ic_table
                    .update_prop_ic(&function, feedback_slot, shape, slot);
            }
            Ok(())
        }
        Op::DefineProp => {
            let object_value = register(interp, pc, args[0])?;
            let key = key_from_const(interp, pc, args[1])?;
            let value = acc(interp)?;
            define_own_data(&mut interp.runtime, object_value, &key, value)?;
            set_acc(interp, value)
        }
        Op::GetElem => {
            let object_value = register(interp, pc, args[0])?;
            let key_value = register(interp, pc, args[1])?;
            if let Some(index) = key_value.as_int32().and_then(|i| u32::try_from(i).ok())
                && let Some(value) =
                    object::builtin_indexed_get(&interp.runtime, object_value, index)?
            {
                return set_acc(interp, value);
            }
            let key = to_key(interp, key_value)?;
            let value = get_property_value(interp, object_value, &key)?;
            set_acc(interp, value)
        }
        Op::SetElem => {
            let object_value = register(interp, pc, args[0])?;
            let key_value = register(interp, pc, args[1])?;
            let value = acc(interp)?;
            if let Some(index) = key_value.as_int32().and_then(|i| u32::try_from(i).ok())
                && object::builtin_indexed_set(&mut interp.runtime, object_value, index, value)?
            {
                return set_acc(interp, value);
            }
            let key = to_key(interp, key_value)?;
            let strict = current_strict(interp);
            set_property_value(interp, object_value, &key, value, strict)
        }
        Op::DefineElem => {
            let object_value = register(interp, pc, args[0])?;
            let key_value = register(interp, pc, args[1])?;
            let key = to_key(interp, key_value)?;
            let value = acc(interp)?;
            define_own_data(&mut interp.runtime, object_value, &key, value)?;
            set_acc(interp, value)
        }
        Op::DeleteProp => {
            let object_value = register(interp, pc, args[0])?;
            let key = key_from_const(interp, pc, args[1])?;
            let deleted = delete_property(&mut interp.runtime, object_value, &key)?;
            set_acc(interp, Value::from_bool(deleted))
        }
        Op::DeleteElem => {
            let object_value = register(interp, pc, args[0])?;
            let key_value = register(interp, pc, args[1])?;
            let key = to_key(interp, key_value)?;
            let deleted = delete_property(&mut interp.runtime, object_value, &key)?;
            set_acc(interp, Value::from_bool(deleted))
        }
        Op::SetProto => {
            let object_value = register(interp, pc, args[0])?;
            let proto = acc(interp)?;
            set_proto(&mut interp.runtime, object_value, proto)?;
            Ok(())
        }
        Op::GetProto => {
            let object_value = register(interp, pc, args[0])?;
            let proto = prototype_of(interp, object_value)?;
            set_acc(interp, proto)
        }
        Op::SetHome => {
            let function = register(interp, pc, args[0])?;
            let home = register(interp, pc, args[1])?;
            if let Some(data) = atom_objects::function_data_mut(&mut interp.runtime.heap, function) {
                data.set_home(home);
            } else {
                object::hidden_set(&mut interp.runtime, function, "home", home)?;
            }
            Ok(())
        }
        Op::GetSuperProp => {
            let key = key_from_const(interp, pc, args[0])?;
            let value = super_get(interp, &key)?;
            set_acc(interp, value)
        }
        Op::GetSuperElem => {
            let key_value = register(interp, pc, args[0])?;
            let key = to_key(interp, key_value)?;
            let value = super_get(interp, &key)?;
            set_acc(interp, value)
        }
        Op::SetSuperProp | Op::SetSuperElem => {
            let key = if op == Op::SetSuperProp {
                key_from_const(interp, pc, args[0])?
            } else {
                let key_value = register(interp, pc, args[0])?;
                to_key(interp, key_value)?
            };
            let value = acc(interp)?;
            let strict = current_strict(interp);
            super_set(interp, &key, value, strict)
        }
        Op::DefineGetter | Op::DefineSetter => {
            let object_value = register(interp, pc, args[0])?;
            let key = key_from_const(interp, pc, args[1])?;
            define_method_accessor(interp, object_value, &key, op == Op::DefineGetter)
        }
        Op::DefineGetterComputed | Op::DefineSetterComputed => {
            let object_value = register(interp, pc, args[0])?;
            let key_value = register(interp, pc, args[1])?;
            let key = to_key(interp, key_value)?;
            define_method_accessor(interp, object_value, &key, op == Op::DefineGetterComputed)
        }
        _ => {
            if matches!(op, Op::ImportModule | Op::ExportStar) {
                crate::module::execute(interp, pc, op, args)
            } else {
                crate::iterate::execute(interp, pc, op, args)
            }
        }
    }
}

fn define_method_accessor(
    interp: &mut Interpreter,
    object_value: Value,
    key: &PropertyKey,
    is_getter: bool,
) -> Result<(), RuntimeError> {
    let function = acc(interp)?;
    let (getter, setter) = if is_getter {
        (Some(function), None)
    } else {
        (None, Some(function))
    };
    define_accessor(&mut interp.runtime, object_value, key, getter, setter)?;
    set_acc(interp, function)
}

fn prototype_of(interp: &mut Interpreter, value: Value) -> Result<Value, RuntimeError> {
    if is_object_like(&interp.runtime, value) || interp.runtime.is_function(value) {
        return Ok(get_proto(&interp.runtime, value));
    }
    if value.is_number() {
        return Ok(interp.runtime.intrinsics.number_proto);
    }
    if value.is_boolean() {
        return Ok(interp.runtime.intrinsics.boolean_proto);
    }
    if interp.runtime.is_string(value) {
        return Ok(interp.runtime.intrinsics.string_proto);
    }
    Err(RuntimeError::TypeError(
        "não é possível obter protótipo".to_string(),
    ))
}

fn home_object(interp: &Interpreter) -> Result<Value, RuntimeError> {
    let callee = interp
        .stack
        .top()
        .ok_or(RuntimeError::MissingFrame)?
        .callee();
    atom_objects::function_data(&interp.runtime.heap, callee)
        .map(|data| data.home())
        .filter(|value| !value.is_undefined())
        .or_else(|| {
            object::hidden_get(&interp.runtime, callee, "home")
                .filter(|value| !value.is_undefined())
        })
        .ok_or_else(|| RuntimeError::TypeError("super fora de método".to_string()))
}

fn super_base(interp: &Interpreter) -> Result<Value, RuntimeError> {
    let home = home_object(interp)?;
    Ok(get_proto(&interp.runtime, home))
}

fn super_get(interp: &mut Interpreter, key: &PropertyKey) -> Result<Value, RuntimeError> {
    let base = super_base(interp)?;
    if !is_object_like(&interp.runtime, base) && !interp.runtime.is_function(base) {
        return Ok(Value::UNDEFINED);
    }
    let this = interp.stack.top().ok_or(RuntimeError::MissingFrame)?.this();
    let lookup = object::get_property(&mut interp.runtime, base, key);
    match lookup {
        object::PropertyLookup::Data(value) => Ok(value),
        object::PropertyLookup::Getter(getter) => interp.invoke_callable(getter, this, &[], false),
        object::PropertyLookup::Missing => Ok(Value::UNDEFINED),
    }
}

fn super_set(
    interp: &mut Interpreter,
    key: &PropertyKey,
    value: Value,
    strict: bool,
) -> Result<(), RuntimeError> {
    let base = super_base(interp)?;
    let this = interp.stack.top().ok_or(RuntimeError::MissingFrame)?.this();
    if !is_object_like(&interp.runtime, base) && !interp.runtime.is_function(base) {
        return set_acc(interp, value);
    }
    let outcome = object::set_property(&mut interp.runtime, base, key, value, strict)?;
    match outcome {
        object::SetOutcome::Done => {
            if is_object_like(&interp.runtime, this) {
                define_own_data(&mut interp.runtime, this, key, value)?;
            }
            set_acc(interp, value)
        }
        object::SetOutcome::Setter(setter) => {
            let _ = interp.invoke_callable(setter, this, &[value], false)?;
            set_acc(interp, value)
        }
    }
}

fn enumerable_keys(
    interp: &mut Interpreter,
    source: Value,
) -> Result<Vec<PropertyKey>, RuntimeError> {
    let mut result: Vec<PropertyKey> = Vec::new();
    if source.is_null() || source.is_undefined() {
        return Ok(result);
    }
    let mut current = source;
    for _ in 0..64 {
        if !is_object_like(&interp.runtime, current) && !interp.runtime.is_string(current) {
            break;
        }
        let keys = own_keys(&mut interp.runtime, current)?;
        for key in keys {
            if interp.runtime.is_string(current)
                && key.as_utf16() == "length".encode_utf16().collect::<Vec<u16>>().as_slice()
            {
                continue;
            }
            if !result.iter().any(|existing| existing == &key) {
                result.push(key);
            }
        }
        if interp.runtime.is_string(current) {
            break;
        }
        current = get_proto(&interp.runtime, current);
    }
    Ok(result)
}

fn spread_values(interp: &mut Interpreter, source: Value) -> Result<Vec<Value>, RuntimeError> {
    crate::iterate::collect_iterable(interp, source)
}
