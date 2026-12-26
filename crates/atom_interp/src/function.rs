//! Closures, chamadas, construtores, `this`, `new.target` e `arguments`.

use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_value::Value;

use crate::RuntimeError;
use crate::builtins::{self, NativeId};
use crate::env;
use crate::interp::Interpreter;
use crate::object::{
    self, PropertyLookup, alloc_array_value, alloc_object_with_proto, define_own_data,
    get_property, hidden_get, hidden_set, is_object_like,
};
use crate::runtime::Runtime;
use crate::stack::FrameState;

/// Limite de chamadas reentrantes (nativas que chamam JavaScript).
const MAX_NATIVE_DEPTH: usize = 64;

fn units_of(name: &str) -> Vec<u16> {
    name.encode_utf16().collect()
}

impl Interpreter {
    /// Acesso mutável ao runtime para os módulos internos.
    pub(crate) fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.runtime
    }

    /// Cria um objeto função a partir de uma função compilada.
    pub(crate) fn create_closure(&mut self, info: Rc<FunctionInfo>) -> Result<Value, RuntimeError> {
        let (frame_env, frame_this, frame_new_target) = {
            let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
            (
                frame
                    .env()
                    .map(Value::from_cell)
                    .unwrap_or(Value::UNDEFINED),
                frame.this(),
                frame.new_target(),
            )
        };
        self.create_closure_in(info, frame_env, frame_this, frame_new_target)
    }

    pub(crate) fn create_closure_in(
        &mut self,
        info: Rc<FunctionInfo>,
        frame_env: Value,
        frame_this: Value,
        frame_new_target: Value,
    ) -> Result<Value, RuntimeError> {
        let rt = &mut self.runtime;
        let function_proto = rt.intrinsics.function_proto;
        let function = alloc_object_with_proto(rt, function_proto)?;
        let guard = rt.roots.pin(function);
        hidden_set(rt, function, "fun", Value::TRUE)?;
        let cell = function
            .as_cell()
            .ok_or_else(|| RuntimeError::TypeError("função inválida".to_string()))?;
        rt.functions.insert(cell, info.clone());
        hidden_set(rt, function, "env", frame_env)?;
        hidden_set(rt, function, "home", Value::UNDEFINED)?;
        if info.is_arrow {
            hidden_set(rt, function, "this", frame_this)?;
            hidden_set(rt, function, "newtarget", frame_new_target)?;
        }
        let name_value = rt.intern_ascii(&info.name)?;
        let name_guard = rt.roots.pin(name_value);
        define_own_data(
            rt,
            function,
            &atom_objects::PropertyKey::from_utf8("name"),
            name_value,
        )?;
        drop(name_guard);
        define_own_data(
            rt,
            function,
            &atom_objects::PropertyKey::from_utf8("length"),
            Value::from_f64(f64::from(info.param_count)),
        )?;
        if !info.is_arrow && !info.is_generator && !info.is_async {
            let proto = object::alloc_object_value(rt)?;
            let proto_guard = rt.roots.pin(proto);
            define_own_data(
                rt,
                function,
                &atom_objects::PropertyKey::from_utf8("prototype"),
                proto,
            )?;
            define_own_data(
                rt,
                proto,
                &atom_objects::PropertyKey::from_utf8("constructor"),
                function,
            )?;
            drop(proto_guard);
        }
        drop(guard);
        Ok(function)
    }

    fn read_closure_env(&self, function: Value) -> Option<atom_value::CellId> {
        hidden_get(&self.runtime, function, "env")
            .and_then(|value| value.as_cell())
            .or(self.runtime.global_env)
    }

    fn bind_arguments(
        &mut self,
        env_cell: atom_value::CellId,
        args: &[Value],
        declare: bool,
    ) -> Result<Value, RuntimeError> {
        let rt = &mut self.runtime;
        let array = alloc_array_value(rt)?;
        let guard = rt.roots.pin(array);
        for (index, value) in args.iter().enumerate() {
            atom_objects::array_set(&mut rt.heap, array, index as u32, *value)?;
        }
        if declare {
            env::declare_binding(rt, env_cell, &units_of("arguments"), true, true, array)?;
        }
        drop(guard);
        Ok(array)
    }

    /// Empilha um frame para uma função JavaScript compilada.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_js_call(
        &mut self,
        function: Value,
        info: Rc<FunctionInfo>,
        this: Value,
        args: &[Value],
        construct: bool,
        new_target: Value,
        args_array: Option<Value>,
    ) -> Result<(), RuntimeError> {
        let is_arrow = info.is_arrow;
        let strict = info.strict;
        let derived = info.is_derived_constructor && construct;
        let (mut this_value, mut new_target_value) = (this, new_target);
        if is_arrow {
            let rt = &self.runtime;
            this_value = hidden_get(rt, function, "this").unwrap_or(Value::UNDEFINED);
            new_target_value = hidden_get(rt, function, "newtarget").unwrap_or(Value::UNDEFINED);
        } else if !strict && !construct && (this_value.is_undefined() || this_value.is_null()) {
            this_value = self.runtime.global_object;
        }
        if derived {
            this_value = Value::EMPTY;
        }
        let parent_env = self.read_closure_env(function);
        let (outer_env, func_env_guard) = if info.is_named_expression && !is_arrow {
            let func_env = env::create_env(&mut self.runtime, parent_env, false, None)?;
            let guard = self.runtime.roots.pin(Value::from_cell(func_env));
            let units: Vec<u16> = info.name.encode_utf16().collect();
            env::declare_binding(&mut self.runtime, func_env, &units, false, true, function)?;
            (Some(func_env), Some(guard))
        } else {
            (parent_env, None)
        };
        let env_cell = env::create_env(&mut self.runtime, outer_env, true, None)?;
        let env_guard = self.runtime.roots.pin(Value::from_cell(env_cell));
        drop(func_env_guard);
        let arguments_array = match args_array {
            Some(array) => array,
            None => self.bind_arguments(env_cell, args, !is_arrow)?,
        };
        let arguments_guard = self.runtime.roots.pin(arguments_array);
        let state = FrameState {
            env: Value::from_cell(env_cell),
            callee: function,
            this: this_value,
            new_target: new_target_value,
            arguments: arguments_array,
            is_construct: construct,
        };
        let caller_index = self.stack.depth().checked_sub(1);
        let derived_fields = if derived {
            hidden_get(&self.runtime, function, "fields").unwrap_or(Value::UNDEFINED)
        } else {
            Value::UNDEFINED
        };
        self.stack.push_call(info, caller_index, state, false)?;
        if let Some(frame) = self.stack.top() {
            frame.set_generator(Value::UNDEFINED);
            frame.set_internal(crate::stack::INTERNAL_RESERVED, derived_fields);
        }
        drop(arguments_guard);
        drop(env_guard);
        Ok(())
    }

    /// Prepara `new` para uma função JavaScript: cria `this` e protótipo.
    fn construct_this(&mut self, function: Value) -> Result<(Value, Value), RuntimeError> {
        let key = atom_objects::PropertyKey::from_utf8("prototype");
        let proto = {
            let rt = &mut self.runtime;
            match get_property(rt, function, &key) {
                PropertyLookup::Data(value) if is_object_like(rt, value) => value,
                _ => rt.intrinsics.object_proto,
            }
        };
        let rt = &mut self.runtime;
        let this = alloc_object_with_proto(rt, proto)?;
        Ok((function, this))
    }

    /// Chama ou constrói um valor chamável a partir de um opcode.
    pub(crate) fn call_value(
        &mut self,
        function: Value,
        this: Value,
        args: &[Value],
        construct: bool,
    ) -> Result<(), RuntimeError> {
        if let Some(host_idx) = object::host_native_id(&self.runtime, function) {
            let func = self.runtime.host_natives[host_idx];
            if construct {
                let constructable =
                    hidden_get(&self.runtime, function, "ctor") == Some(Value::TRUE);
                if !constructable {
                    return Err(RuntimeError::TypeError(
                        "função não é um construtor".to_string(),
                    ));
                }
            }
            let result = func(self, this, args).map_err(crate::host_impl::host_error_to_runtime)?;
            let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
            frame.set_accumulator(result);
            return Ok(());
        }
        if let Some(id) = object::native_id(&self.runtime, function) {
            let Some(native) = NativeId::from_i32(id) else {
                return Err(RuntimeError::TypeError(
                    "função nativa desconhecida".to_string(),
                ));
            };
            if construct {
                let constructable =
                    hidden_get(&self.runtime, function, "ctor") == Some(Value::TRUE);
                if !constructable {
                    return Err(RuntimeError::TypeError(
                        "função não é um construtor".to_string(),
                    ));
                }
            }
            let result = builtins::call_native(self, native, this, args, construct, function)?;
            let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
            frame.set_accumulator(result);
            return Ok(());
        }
        let Some(info) = object::function_info(&self.runtime, function) else {
            return Err(RuntimeError::TypeError(
                "valor não é uma função".to_string(),
            ));
        };
        if construct {
            if info.is_arrow || info.is_async || info.is_generator {
                return Err(RuntimeError::TypeError(
                    "função não é um construtor".to_string(),
                ));
            }
            if info.is_derived_constructor {
                self.push_js_call(function, info, Value::EMPTY, args, true, function, None)?;
            } else {
                let (_, this) = self.construct_this(function)?;
                let this_guard = self.runtime.roots.pin(this);
                self.run_class_fields(function, this)?;
                self.push_js_call(function, info, this, args, true, function, None)?;
                drop(this_guard);
            }
        } else if info.is_async {
            let promise = self.start_async_function(function, info, this, args)?;
            let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
            frame.set_accumulator(promise);
        } else if info.is_generator {
            let generator = self.create_generator(function, info, this, args)?;
            let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
            frame.set_accumulator(generator);
        } else {
            self.push_js_call(function, info, this, args, false, Value::UNDEFINED, None)?;
        }
        Ok(())
    }

    fn run_class_fields(&mut self, function: Value, this: Value) -> Result<(), RuntimeError> {
        let fields = hidden_get(&self.runtime, function, "fields");
        if let Some(fields) = fields
            && object::is_callable(&self.runtime, fields)
        {
            let _ = self.invoke_callable(fields, this, &[], false)?;
        }
        Ok(())
    }

    /// Executa uma chamada síncrona a partir de código nativo (callbacks,
    /// getters, setters e construtores internos), com limite de aninhamento.
    pub(crate) fn invoke_callable(
        &mut self,
        function: Value,
        this: Value,
        args: &[Value],
        construct: bool,
    ) -> Result<Value, RuntimeError> {
        if let Some(host_idx) = object::host_native_id(&self.runtime, function) {
            let func = self.runtime.host_natives[host_idx];
            if construct {
                let constructable =
                    hidden_get(&self.runtime, function, "ctor") == Some(Value::TRUE);
                if !constructable {
                    return Err(RuntimeError::TypeError(
                        "função não é um construtor".to_string(),
                    ));
                }
            }
            let result = func(self, this, args).map_err(crate::host_impl::host_error_to_runtime)?;
            return Ok(result);
        }
        if let Some(id) = object::native_id(&self.runtime, function) {
            let Some(native) = NativeId::from_i32(id) else {
                return Err(RuntimeError::TypeError(
                    "função nativa desconhecida".to_string(),
                ));
            };
            if construct && hidden_get(&self.runtime, function, "ctor") != Some(Value::TRUE) {
                return Err(RuntimeError::TypeError(
                    "função não é um construtor".to_string(),
                ));
            }
            return builtins::call_native(self, native, this, args, construct, function);
        }
        let Some(info) = object::function_info(&self.runtime, function) else {
            return Err(RuntimeError::TypeError(
                "valor não é uma função".to_string(),
            ));
        };
        if self.native_depth >= MAX_NATIVE_DEPTH {
            return Err(RuntimeError::RangeError(
                "limite de aninhamento de chamadas nativas excedido".to_string(),
            ));
        }
        if !construct && info.is_async {
            return self.start_async_function(function, info, this, args);
        }
        if !construct && info.is_generator {
            return self.create_generator(function, info, this, args);
        }
        let base_depth = self.stack.depth();
        if construct {
            if info.is_arrow || info.is_async || info.is_generator {
                return Err(RuntimeError::TypeError(
                    "função não é um construtor".to_string(),
                ));
            }
            if info.is_derived_constructor {
                self.push_nested(function, info, Value::EMPTY, args, true, function)?;
            } else {
                let (_, this_object) = self.construct_this(function)?;
                let this_guard = self.runtime.roots.pin(this_object);
                self.run_class_fields(function, this_object)?;
                self.push_nested(function, info, this_object, args, true, function)?;
                drop(this_guard);
            }
        } else {
            self.push_nested(function, info, this, args, false, Value::UNDEFINED)?;
        }
        self.native_depth += 1;
        let result = self.run_until_nested_root();
        self.native_depth -= 1;
        match result {
            Ok(value) => {
                while self.stack.depth() > base_depth {
                    self.stack.pop();
                }
                Ok(value)
            }
            Err(error) => {
                while self.stack.depth() > base_depth {
                    self.stack.pop();
                }
                Err(error)
            }
        }
    }

    fn push_nested(
        &mut self,
        function: Value,
        info: Rc<FunctionInfo>,
        this: Value,
        args: &[Value],
        construct: bool,
        new_target: Value,
    ) -> Result<(), RuntimeError> {
        let is_arrow = info.is_arrow;
        let strict = info.strict;
        let derived = info.is_derived_constructor && construct;
        let (mut this_value, mut new_target_value) = (this, new_target);
        if is_arrow {
            this_value = hidden_get(&self.runtime, function, "this").unwrap_or(Value::UNDEFINED);
            new_target_value =
                hidden_get(&self.runtime, function, "newtarget").unwrap_or(Value::UNDEFINED);
        } else if !strict && !construct && (this_value.is_undefined() || this_value.is_null()) {
            this_value = self.runtime.global_object;
        }
        if derived {
            this_value = Value::EMPTY;
        }
        let parent_env = self.read_closure_env(function);
        let (outer_env, func_env_guard) = if info.is_named_expression && !is_arrow {
            let func_env = env::create_env(&mut self.runtime, parent_env, false, None)?;
            let guard = self.runtime.roots.pin(Value::from_cell(func_env));
            let units: Vec<u16> = info.name.encode_utf16().collect();
            env::declare_binding(&mut self.runtime, func_env, &units, false, true, function)?;
            (Some(func_env), Some(guard))
        } else {
            (parent_env, None)
        };
        let env_cell = env::create_env(&mut self.runtime, outer_env, true, None)?;
        let env_guard = self.runtime.roots.pin(Value::from_cell(env_cell));
        drop(func_env_guard);
        let arguments_array = self.bind_arguments(env_cell, args, !is_arrow)?;
        let arguments_guard = self.runtime.roots.pin(arguments_array);
        let state = FrameState {
            env: Value::from_cell(env_cell),
            callee: function,
            this: this_value,
            new_target: new_target_value,
            arguments: arguments_array,
            is_construct: construct,
        };
        let caller_index = self.stack.depth().checked_sub(1);
        self.stack.push_call(info, caller_index, state, true)?;
        drop(arguments_guard);
        drop(env_guard);
        Ok(())
    }

    /// Lê o argumento `index` do array de `arguments` do frame atual.
    pub(crate) fn load_argument(&self, index: u32) -> Result<Value, RuntimeError> {
        let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
        let arguments = frame.arguments();
        if !self.runtime.is_array(arguments) {
            return Ok(Value::UNDEFINED);
        }
        Ok(
            atom_objects::array_get(&self.runtime.heap, arguments, index)
                .unwrap_or(Value::UNDEFINED),
        )
    }

    /// Cria um array com os argumentos a partir de `start`.
    pub(crate) fn rest_arguments(&mut self, start: u32) -> Result<Value, RuntimeError> {
        let length = {
            let frame = self.stack.top().ok_or(RuntimeError::MissingFrame)?;
            let arguments = frame.arguments();
            atom_objects::array_length(&self.runtime.heap, arguments).unwrap_or(0)
        };
        let rt = &mut self.runtime;
        let result = alloc_array_value(rt)?;
        let guard = rt.roots.pin(result);
        let arguments = self
            .stack
            .top()
            .ok_or(RuntimeError::MissingFrame)?
            .arguments();
        for index in start..length {
            let value =
                atom_objects::array_get(&rt.heap, arguments, index).unwrap_or(Value::UNDEFINED);
            atom_objects::array_set(&mut rt.heap, result, index - start, value)?;
        }
        drop(guard);
        Ok(result)
    }
}
