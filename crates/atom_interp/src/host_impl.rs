use atom_gc::RootSet;
use atom_objects::{
    BuiltinHost, BuiltinIntrinsics, BuiltinPayload, HeapCell, HostError, JsHeap, NativeFn,
    PrimitiveHint, PropertyDescriptor, PropertyKey, ShapeTable, alloc_string, concat_strings,
    string_units,
};
use atom_value::Value;

use crate::RuntimeError;
use crate::interp::Interpreter;
use crate::object::{
    self, PropertyLookup, alloc_array_value, alloc_object_with_proto, define_own_data,
    get_property, hidden_get, hidden_set, own_keys, set_property,
};

pub(crate) fn host_error_to_runtime(err: HostError) -> RuntimeError {
    match err {
        HostError::TypeError(m) => RuntimeError::TypeError(m),
        HostError::RangeError(m) => RuntimeError::RangeError(m),
        HostError::ReferenceError(m) => RuntimeError::ReferenceError(m),
        HostError::SyntaxError(m) => RuntimeError::SyntaxError(m),
        HostError::Error(m) => RuntimeError::TypeError(m),
        HostError::Thrown(v) => RuntimeError::Thrown(v),
        HostError::OutOfMemory => RuntimeError::OutOfMemory,
    }
}

pub(crate) fn runtime_error_to_host(err: RuntimeError) -> HostError {
    match err {
        RuntimeError::TypeError(m) => HostError::TypeError(m),
        RuntimeError::RangeError(m) => HostError::RangeError(m),
        RuntimeError::ReferenceError(m) => HostError::ReferenceError(m),
        RuntimeError::SyntaxError(m) => HostError::SyntaxError(m),
        RuntimeError::Thrown(v) => HostError::Thrown(v),
        RuntimeError::OutOfMemory => HostError::OutOfMemory,
        other => HostError::Error(other.to_string()),
    }
}

fn ensure_host_intrinsics(interp: &mut Interpreter) {
    if !interp.runtime.host_intrinsics.object_proto.is_undefined() {
        return;
    }
    let rt = &mut interp.runtime;
    let obj_proto = rt.intrinsics.object_proto;
    let mut alloc_p = || {
        let p = alloc_object_with_proto(rt, obj_proto).expect("proto");
        std::mem::forget(rt.pin(p));
        p
    };
    let symbol_proto = alloc_p();
    let bigint_proto = alloc_p();
    let regexp_proto = alloc_p();
    let date_proto = alloc_p();
    let map_proto = alloc_p();
    let set_proto = alloc_p();
    let weakmap_proto = alloc_p();
    let weakset_proto = alloc_p();
    let weakref_proto = alloc_p();
    let finalization_registry_proto = alloc_p();
    let array_buffer_proto = alloc_p();
    let shared_array_buffer_proto = alloc_p();
    let data_view_proto = alloc_p();

    let hi = &mut rt.host_intrinsics;
    hi.object_proto = rt.intrinsics.object_proto;
    hi.function_proto = rt.intrinsics.function_proto;
    hi.array_proto = rt.intrinsics.array_proto;
    hi.string_proto = rt.intrinsics.string_proto;
    hi.number_proto = rt.intrinsics.number_proto;
    hi.boolean_proto = rt.intrinsics.boolean_proto;
    hi.error_proto = rt.intrinsics.error_proto;
    hi.type_error_proto = rt.intrinsics.type_error_proto;
    hi.range_error_proto = rt.intrinsics.range_error_proto;
    hi.reference_error_proto = rt.intrinsics.reference_error_proto;
    hi.syntax_error_proto = rt.intrinsics.syntax_error_proto;
    hi.promise_proto = rt.intrinsics.promise_proto;
    hi.generator_proto = rt.intrinsics.generator_proto;
    hi.symbol_proto = symbol_proto;
    hi.bigint_proto = bigint_proto;
    hi.regexp_proto = regexp_proto;
    hi.date_proto = date_proto;
    hi.map_proto = map_proto;
    hi.set_proto = set_proto;
    hi.weakmap_proto = weakmap_proto;
    hi.weakset_proto = weakset_proto;
    hi.weakref_proto = weakref_proto;
    hi.finalization_registry_proto = finalization_registry_proto;
    hi.array_buffer_proto = array_buffer_proto;
    hi.shared_array_buffer_proto = shared_array_buffer_proto;
    hi.data_view_proto = data_view_proto;
}

impl BuiltinHost for Interpreter {
    fn roots(&self) -> &RootSet {
        &self.runtime.roots
    }

    fn heap(&self) -> &JsHeap {
        &self.runtime.heap
    }

    fn heap_mut(&mut self) -> &mut JsHeap {
        &mut self.runtime.heap
    }

    fn shapes_mut(&mut self) -> &mut ShapeTable {
        &mut self.runtime.shapes
    }

    fn collect_gc(&mut self) -> usize {
        self.runtime.ic_table.prune_dead_functions();
        self.runtime.heap.collect().freed
    }

    fn intern_utf8(&mut self, text: &str) -> Result<Value, HostError> {
        self.runtime
            .intern_ascii(text)
            .map_err(runtime_error_to_host)
    }

    fn intern_utf16(&mut self, units: &[u16]) -> Result<Value, HostError> {
        self.runtime
            .intern_units(units)
            .map_err(runtime_error_to_host)
    }

    fn alloc_string(&mut self, units: &[u16]) -> Result<Value, HostError> {
        Ok(alloc_string(&mut self.runtime.heap, units)?)
    }

    fn string_units(&self, value: Value) -> Option<Vec<u16>> {
        string_units(&self.runtime.heap, value).ok()
    }

    fn concat_strings(&mut self, left: Value, right: Value) -> Result<Value, HostError> {
        Ok(concat_strings(&mut self.runtime.heap, left, right)?)
    }

    fn alloc_object(&mut self, proto: Value) -> Result<Value, HostError> {
        alloc_object_with_proto(&mut self.runtime, proto).map_err(runtime_error_to_host)
    }

    fn alloc_array(&mut self, len: usize) -> Result<Value, HostError> {
        let arr = alloc_array_value(&mut self.runtime).map_err(runtime_error_to_host)?;
        let g = self.runtime.roots.pin(arr);
        atom_objects::array_set_length(&mut self.runtime.heap, arr, len as u32)?;
        drop(g);
        Ok(arr)
    }

    fn alloc_builtin(
        &mut self,
        payload: Box<dyn BuiltinPayload>,
        proto: Value,
    ) -> Result<Value, HostError> {
        let pg = self.runtime.roots.pin(proto);
        let val = self.runtime.heap.alloc(HeapCell::Builtin(payload))?;
        let vg = self.runtime.roots.pin(val);
        let backing =
            alloc_object_with_proto(&mut self.runtime, proto).map_err(runtime_error_to_host)?;
        std::mem::forget(self.runtime.pin(backing));
        self.runtime
            .builtin_props
            .insert(val.as_cell().expect("cell"), backing);
        drop(vg);
        drop(pg);
        Ok(val)
    }

    fn get_property(&mut self, object: Value, key: &PropertyKey) -> Result<Value, HostError> {
        if let Some(index) = key.array_index() {
            let handled = object::builtin_indexed_get(&self.runtime, object, index)
                .map_err(runtime_error_to_host)?;
            if let Some(value) = handled {
                return Ok(value);
            }
        }
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        match get_property(&mut self.runtime, target, key) {
            PropertyLookup::Data(v) => Ok(v),
            PropertyLookup::Getter(g) => self.call(g, object, &[]),
            PropertyLookup::Missing => Ok(Value::UNDEFINED),
        }
    }

    fn set_property(
        &mut self,
        object: Value,
        key: &PropertyKey,
        value: Value,
    ) -> Result<bool, HostError> {
        if let Some(index) = key.array_index() {
            let handled = object::builtin_indexed_set(&mut self.runtime, object, index, value)
                .map_err(runtime_error_to_host)?;
            if handled {
                return Ok(true);
            }
        }
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        match set_property(&mut self.runtime, target, key, value, true) {
            Ok(object::SetOutcome::Setter(setter)) => {
                self.call(setter, object, &[value])?;
                Ok(true)
            }
            Ok(object::SetOutcome::Done) => Ok(true),
            Err(e) => Err(runtime_error_to_host(e)),
        }
    }

    fn has_property(&mut self, object: Value, key: &PropertyKey) -> Result<bool, HostError> {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        Ok(!matches!(
            get_property(&mut self.runtime, target, key),
            PropertyLookup::Missing
        ))
    }

    fn has_own_property(&self, object: Value, key: &PropertyKey) -> bool {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        object::has_own_property(&self.runtime, target, key)
    }

    fn delete_property(&mut self, object: Value, key: &PropertyKey) -> Result<bool, HostError> {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        object::delete_property(&mut self.runtime, target, key).map_err(runtime_error_to_host)
    }

    fn own_keys(&mut self, object: Value) -> Result<Vec<PropertyKey>, HostError> {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        own_keys(&mut self.runtime, target).map_err(runtime_error_to_host)
    }

    fn define_own_property(
        &mut self,
        object: Value,
        key: &PropertyKey,
        desc: PropertyDescriptor,
    ) -> Result<bool, HostError> {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        if desc.get.is_some() || desc.set.is_some() {
            object::define_accessor(&mut self.runtime, target, key, desc.get, desc.set)
                .map_err(runtime_error_to_host)?;
        } else if let Some(v) = desc.value {
            define_own_data(&mut self.runtime, target, key, v).map_err(runtime_error_to_host)?;
        } else if !object::has_own_property(&self.runtime, target, key) {
            define_own_data(&mut self.runtime, target, key, Value::UNDEFINED)
                .map_err(runtime_error_to_host)?;
        }
        Ok(true)
    }

    fn get_own_property_descriptor(
        &mut self,
        object: Value,
        key: &PropertyKey,
    ) -> Option<PropertyDescriptor> {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        if object::ensure_function_props_for_key(&mut self.runtime, target, key).is_err() {
            return None;
        }
        if !object::has_own_property(&self.runtime, target, key) {
            return None;
        }
        let getter = object::own_getter(&self.runtime, target, key);
        let setter = object::own_setter(&self.runtime, target, key);
        if getter.is_some() || setter.is_some() {
            return Some(PropertyDescriptor {
                get: getter,
                set: setter,
                enumerable: Some(true),
                configurable: Some(true),
                ..Default::default()
            });
        }
        let v = atom_objects::object_get(&self.runtime.heap, &self.runtime.shapes, target, key)
            .unwrap_or(Value::UNDEFINED);
        Some(PropertyDescriptor {
            value: Some(v),
            writable: Some(true),
            enumerable: Some(true),
            configurable: Some(true),
            ..Default::default()
        })
    }

    fn get_prototype(&self, object: Value) -> Value {
        let target = object
            .as_cell()
            .and_then(|cell| self.runtime.builtin_backing(cell))
            .unwrap_or(object);
        object::get_proto(&self.runtime, target)
    }

    fn set_prototype(&mut self, object: Value, proto: Value) -> Result<bool, HostError> {
        object::set_proto(&mut self.runtime, object, proto)
            .map(|_| true)
            .map_err(runtime_error_to_host)
    }

    fn register_native(
        &mut self,
        name: &str,
        length: u16,
        is_constructor: bool,
        func: NativeFn,
    ) -> Result<Value, HostError> {
        ensure_host_intrinsics(self);
        let idx = self.runtime.host_natives.len();
        self.runtime.host_natives.push(func);
        let fn_proto = self.runtime.intrinsics.function_proto;
        let obj =
            alloc_object_with_proto(&mut self.runtime, fn_proto).map_err(runtime_error_to_host)?;
        let g = self.runtime.roots.pin(obj);
        hidden_set(
            &mut self.runtime,
            obj,
            "host_native",
            Value::from_i32(idx as i32),
        )
        .map_err(runtime_error_to_host)?;
        if is_constructor {
            hidden_set(&mut self.runtime, obj, "ctor", Value::TRUE)
                .map_err(runtime_error_to_host)?;
        }
        let n = self
            .runtime
            .intern_ascii(name)
            .map_err(runtime_error_to_host)?;
        define_own_data(&mut self.runtime, obj, &PropertyKey::from_utf8("name"), n)
            .map_err(runtime_error_to_host)?;
        define_own_data(
            &mut self.runtime,
            obj,
            &PropertyKey::from_utf8("length"),
            Value::from_i32(i32::from(length)),
        )
        .map_err(runtime_error_to_host)?;
        drop(g);
        Ok(obj)
    }

    fn call(&mut self, callee: Value, this: Value, args: &[Value]) -> Result<Value, HostError> {
        self.invoke_callable(callee, this, args, false)
            .map_err(runtime_error_to_host)
    }

    fn construct(
        &mut self,
        callee: Value,
        args: &[Value],
        _new_target: Value,
    ) -> Result<Value, HostError> {
        self.invoke_callable(callee, Value::UNDEFINED, args, true)
            .map_err(runtime_error_to_host)
    }

    fn is_callable(&self, value: Value) -> bool {
        object::is_callable(&self.runtime, value)
    }

    fn is_constructor(&self, value: Value) -> bool {
        if !object::is_callable(&self.runtime, value) {
            return false;
        }
        hidden_get(&self.runtime, value, "ctor") == Some(Value::TRUE)
            || object::function_info(&self.runtime, value).is_some()
    }

    fn is_object(&self, value: Value) -> bool {
        object::is_object_like(&self.runtime, value)
            || value.as_cell().is_some_and(|c| {
                matches!(
                    self.runtime.heap.get(c).map(|cell| cell.data()),
                    Some(HeapCell::Builtin(_))
                )
            })
    }

    fn to_boolean(&self, value: Value) -> bool {
        self.runtime.coerce_boolean(value)
    }

    fn to_number(&mut self, value: Value) -> Result<f64, HostError> {
        let primitive = self.to_primitive(value, PrimitiveHint::Number)?;
        self.runtime
            .coerce_number(primitive)
            .map_err(runtime_error_to_host)
    }

    fn to_string(&mut self, value: Value) -> Result<Value, HostError> {
        let primitive = self.to_primitive(value, PrimitiveHint::String)?;
        self.runtime
            .coerce_string(primitive)
            .map_err(runtime_error_to_host)
    }

    fn to_primitive(&mut self, value: Value, hint: PrimitiveHint) -> Result<Value, HostError> {
        if !object::is_object_like(&self.runtime, value) {
            return Ok(value);
        }

        let names = match hint {
            PrimitiveHint::String => ["toString", "valueOf"],
            PrimitiveHint::Default | PrimitiveHint::Number => ["valueOf", "toString"],
        };
        let _value_guard = self.runtime.roots.pin(value);
        for name in names {
            let method = self.get_property(value, &PropertyKey::from_utf8(name))?;
            if !self.is_callable(method) {
                continue;
            }
            let _method_guard = self.runtime.roots.pin(method);
            let result = self.call(method, value, &[])?;
            if !object::is_object_like(&self.runtime, result) {
                return Ok(result);
            }
        }
        Err(HostError::TypeError(
            "Cannot convert object to primitive value".to_string(),
        ))
    }

    fn to_property_key(&mut self, value: Value) -> Result<PropertyKey, HostError> {
        let s = self
            .runtime
            .coerce_property_key(value)
            .map_err(runtime_error_to_host)?;
        let units = self.string_units(s).unwrap_or_default();
        Ok(PropertyKey::from_utf16(&units))
    }

    fn global_object(&self) -> Value {
        self.runtime.global_object
    }

    fn intrinsics(&self) -> &BuiltinIntrinsics {
        &self.runtime.host_intrinsics
    }

    fn intrinsics_mut(&mut self) -> &mut BuiltinIntrinsics {
        ensure_host_intrinsics(self);
        &mut self.runtime.host_intrinsics
    }

    fn enqueue_microtask(&mut self, job: Value, args: Vec<Value>) -> Result<(), HostError> {
        let mut guards = Vec::with_capacity(args.len() + 1);
        guards.push(self.runtime.roots.pin(job));
        for arg in &args {
            guards.push(self.runtime.roots.pin(*arg));
        }
        self.runtime
            .microtasks
            .push_back(crate::promise::Microtask::Callback {
                job,
                args,
                _guards: guards,
            });
        Ok(())
    }

    fn print(&mut self, text: &str) {
        self.runtime.write_stdout_line(text);
    }

    fn next_symbol_id(&mut self) -> u64 {
        let id = self.runtime.next_symbol_id;
        self.runtime.next_symbol_id += 1;
        id
    }

    fn eval_expression(&mut self, source: &str) -> Result<Value, HostError> {
        let info = atom_compiler::compile_expression(source)
            .map_err(|e| HostError::SyntaxError(e.to_string()))?;
        let fun = self.create_closure(info).map_err(runtime_error_to_host)?;
        self.invoke_callable(fun, self.runtime.global_object, &[], false)
            .map_err(runtime_error_to_host)
    }

    fn eval_script(&mut self, source: &str) -> Result<Value, HostError> {
        let info = atom_compiler::compile_script(source)
            .map_err(|e| HostError::SyntaxError(e.to_string()))?;
        let fun = self.create_closure(info).map_err(runtime_error_to_host)?;
        self.invoke_callable(fun, self.runtime.global_object, &[], false)
            .map_err(runtime_error_to_host)
    }
}
