//! Loop do interpretador com pilha própria e sem recursão para chamadas JS.

use std::rc::Rc;

use atom_bytecode::{Constant, FunctionInfo, Op, decode_verified, verify};
use atom_gc::RootSet;
use atom_objects::JsHeap;
use atom_value::Value;

use crate::RuntimeError;
use crate::builtins::ErrorKind;
use crate::ops;
use crate::runtime::Runtime;
use crate::stack::{
    DEFAULT_SLOT_LIMIT, DEFAULT_STACK_LIMIT, Frame, FrameKind, FrameState, VmStack,
};

/// Máquina virtual de bytecode do ATOM.
pub struct Interpreter {
    pub(crate) stack: VmStack,
    pub(crate) runtime: Runtime,
    pub(crate) native_depth: usize,
    pub(crate) jit: crate::jit::JitCache,
}

impl std::fmt::Debug for Interpreter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Interpreter")
            .field("stack", &self.stack)
            .field("runtime", &self.runtime)
            .finish()
    }
}

impl Interpreter {
    /// Cria um interpretador com os limites padrão de pilha.
    pub fn new() -> Self {
        Self::with_stack_limit(DEFAULT_STACK_LIMIT)
    }

    /// Cria um interpretador com limite de frames explícito.
    pub fn with_stack_limit(frame_limit: usize) -> Self {
        Self::with_roots(RootSet::new(), frame_limit)
    }

    /// Cria um interpretador usando o `RootSet` dado para frames e heap.
    pub fn with_roots(roots: RootSet, frame_limit: usize) -> Self {
        let stack = VmStack::with_limits(roots.clone(), frame_limit, DEFAULT_SLOT_LIMIT);
        let runtime = Runtime::new(roots);
        Self {
            stack,
            runtime,
            native_depth: 0,
            jit: crate::jit::JitCache::new(),
        }
    }

    /// Conjunto de raízes de GC usado pelos frames e pelo heap.
    pub fn roots(&self) -> &RootSet {
        self.runtime.roots()
    }

    /// Heap de strings/objetos do interpretador (somente leitura).
    pub fn heap(&self) -> &JsHeap {
        self.runtime.heap()
    }

    /// Heap do interpretador para alocação/inspeção em testes e integrações.
    pub fn heap_mut(&mut self) -> &mut JsHeap {
        self.runtime.heap_mut()
    }

    /// Pilha de execução (somente leitura).
    pub fn stack(&self) -> &VmStack {
        &self.stack
    }

    /// Pilha de execução para inspeção/controle de limites.
    pub fn stack_mut(&mut self) -> &mut VmStack {
        &mut self.stack
    }

    /// Coletor de perfil e contadores de funções quentes (OPT-01).
    pub(crate) fn current_function(&self) -> Result<Rc<FunctionInfo>, RuntimeError> {
        Ok(self.frame()?.function().clone())
    }

    pub fn profiler(&self) -> &crate::profile::Profiler {
        &self.runtime.profiler
    }

    /// Coletor de perfil mutável (para habilitar/limpar medições explícitas).
    pub fn profiler_mut(&mut self) -> &mut crate::profile::Profiler {
        &mut self.runtime.profiler
    }

    /// Tabela de inline caches (OPT-02).
    pub fn ic_table(&self) -> &crate::ic::IcTable {
        &self.runtime.ic_table
    }

    /// Executa uma função compilada até o frame raiz retornar e drena microtasks.
    pub fn run(&mut self, function: Rc<FunctionInfo>) -> Result<Value, RuntimeError> {
        let value = self.run_no_drain(function)?;
        let value_guard = self.runtime.roots.pin(value);
        self.drain_microtasks()?;
        drop(value_guard);
        self.runtime.flush_stdout();
        Ok(value)
    }

    /// Executa uma função compilada sem drenar a fila de microtasks (para event loop externo).
    pub fn run_no_drain(&mut self, function: Rc<FunctionInfo>) -> Result<Value, RuntimeError> {
        if !self.stack.is_empty() {
            return Err(RuntimeError::StackNotEmpty);
        }
        let res = match self.run_root_no_drain(function) {
            Ok(value) => Ok(value),
            Err(error) => {
                self.stack.clear();
                Err(error)
            }
        };
        self.runtime.flush_stdout();
        res
    }

    fn run_root_no_drain(&mut self, function: Rc<FunctionInfo>) -> Result<Value, RuntimeError> {
        verify(&function).map_err(RuntimeError::InvalidBytecode)?;
        let is_module = function.is_module;
        let env = self
            .runtime
            .global_env
            .map(Value::from_cell)
            .unwrap_or(Value::UNDEFINED);
        let this = if is_module {
            Value::UNDEFINED
        } else {
            self.runtime.global_object
        };
        let state = FrameState {
            env,
            callee: Value::UNDEFINED,
            this,
            new_target: Value::UNDEFINED,
            arguments: Value::UNDEFINED,
            is_construct: false,
        };
        let profile = self.runtime.profiler.enabled;
        let fn_name = if profile {
            let name = function.name.clone();
            self.runtime.profiler.record_call(&name);
            Some(name)
        } else {
            None
        };
        let start = if profile {
            Some(std::time::Instant::now())
        } else {
            None
        };
        self.stack.push_call(function, None, state, true, &[])?;
        let res = self.run_loop();
        if let (Some(name), Some(start)) = (fn_name.as_deref(), start) {
            self.runtime.profiler.record_duration(name, start);
        }
        res
    }

    /// Executa o loop até um frame `nested_root` retornar ou um erro sair.
    pub(crate) fn run_loop(&mut self) -> Result<Value, RuntimeError> {
        loop {
            let fetched = {
                let frame = self.stack.top_mut().ok_or_else(|| RuntimeError::MissingFrame)?;
                let pc = frame.pc();
                if pc >= frame.function().code.len() {
                    None
                } else {
                    let is_first =
                        pc == 0 && frame.kind() == FrameKind::Interpreter && frame.entry_pending;
                    let (op, args, len) = {
                        let code = &frame.function().code;
                        decode_verified(code, pc)
                    };
                    if !is_first {
                        frame.fault_pc = pc;
                        frame.set_pc(pc + len);
                    }
                    Some((pc, is_first, op, args, len))
                }
            };
            let Some((pc, is_first, op, args, len)) = fetched else {
                if let Some(result) = self.finish_frame(Value::UNDEFINED)? {
                    return Ok(result);
                }
                continue;
            };
            if is_first {
                if let Some(frame) = self.stack.top_mut() {
                    frame.entry_pending = false;
                }
                match self.try_jit_top_frame() {
                    Ok(Some(outcome)) => match outcome {
                        Some(result) => return Ok(result),
                        None => continue,
                    },
                    Ok(None) => {}
                    Err(error) => {
                        if let Some(frame) = self.stack.top_mut() {
                            frame.fault_pc = pc;
                        }
                        if let Some(result) = self.handle_error(error)? {
                            return Ok(result);
                        }
                        continue;
                    }
                }
                let frame = self.frame_mut()?;
                frame.fault_pc = pc;
                frame.set_pc(pc + len);
            }
            match self.execute(pc, op, &args) {
                Ok(Some(result)) => return Ok(result),
                Ok(None) => {}
                Err(error) => {
                    if let Some(result) = self.handle_error(error)? {
                        return Ok(result);
                    }
                }
            }
        }
    }

    /// Ponto de entrada para chamadas nativas que executam JavaScript.
    pub(crate) fn run_until_nested_root(&mut self) -> Result<Value, RuntimeError> {
        self.run_loop()
    }

    #[inline]
    fn execute(
        &mut self,
        pc: usize,
        op: Op,
        args: &[u32; 5],
    ) -> Result<Option<Value>, RuntimeError> {
        match op {
            Op::LoadUndefined => self.set_acc(Value::UNDEFINED)?,
            Op::LoadNull => self.set_acc(Value::NULL)?,
            Op::LoadTrue => self.set_acc(Value::TRUE)?,
            Op::LoadFalse => self.set_acc(Value::FALSE)?,
            Op::LoadConst => {
                let index = args[0];
                // Empréstimo disjunto: a constante vem do frame (`stack`) e o
                // internamento aloca no `runtime`. Sem clonar o `Rc<FunctionInfo>`.
                let value = {
                    let frame = self.stack.top().ok_or_else(|| RuntimeError::MissingFrame)?;
                    let constants = &frame.function().constants;
                    match constants.get(index as usize) {
                        Some(Constant::Number(number)) => Value::from_f64(*number),
                        Some(Constant::String(units)) => self.runtime.intern_units(units)?,
                        Some(Constant::BigInt(units)) => {
                            let bi = crate::bigint::parse_bigint_units(units)?;
                            crate::bigint::alloc_bigint(&mut self.runtime, &bi)?
                        }
                        None => return Err(RuntimeError::InvalidConstant { pc, index }),
                    }
                };
                self.set_acc(value)?;
            }
            Op::LoadReg => {
                let register = args[0] as u16;
                let frame = self.stack.top().ok_or_else(|| RuntimeError::MissingFrame)?;
                let value = frame
                    .register(register)
                    .ok_or_else(|| RuntimeError::InvalidRegister { pc, register })?;
                frame.set_accumulator(value);
            }
            Op::StoreReg => {
                let register = args[0] as u16;
                let frame = self.stack.top().ok_or_else(|| RuntimeError::MissingFrame)?;
                let value = frame.accumulator();
                if !frame.set_register(register, value) {
                    return Err(RuntimeError::InvalidRegister { pc, register });
                }
            }
            Op::LoadTdz => {
                let register = args[0] as u16;
                if !self.frame()?.set_register(register, Value::EMPTY) {
                    return Err(RuntimeError::InvalidRegister { pc, register });
                }
            }
            Op::LoadRegTdz => {
                let value = self.read_register(pc, args[0])?;
                if value.is_empty() {
                    let function = self.current_function()?;
                    let units = crate::vm_ops::constant_units_of(&function, pc, args[1])?;
                    return Err(RuntimeError::ReferenceError(format!(
                        "Cannot access '{}' before initialization",
                        String::from_utf16_lossy(units)
                    )));
                }
                self.set_acc(value)?;
            }
            Op::ThrowTypeError => {
                let function = self.current_function()?;
                let units = crate::vm_ops::constant_units_of(&function, pc, args[0])?;
                return Err(RuntimeError::TypeError(String::from_utf16_lossy(units)));
            }
            Op::LoadThis => {
                let frame = self.stack.top().ok_or_else(|| RuntimeError::MissingFrame)?;
                let this = frame.this();
                if this.is_empty() {
                    return Err(RuntimeError::ReferenceError(
                        "this usado antes de super()".to_string(),
                    ));
                }
                frame.set_accumulator(this);
            }
            Op::LoadNewTarget => {
                let frame = self.stack.top().ok_or_else(|| RuntimeError::MissingFrame)?;
                let value = frame.new_target();
                frame.set_accumulator(value);
            }
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Mod
            | Op::Pow
            | Op::BitOr
            | Op::BitXor
            | Op::BitAnd
            | Op::Shl
            | Op::Shr
            | Op::Ushr
            | Op::Eq
            | Op::Ne
            | Op::StrictEq
            | Op::StrictNe
            | Op::Lt
            | Op::Le
            | Op::Gt
            | Op::Ge => {
                self.binary_op(pc, op, args[0])?;
            }
            Op::Inc => {
                let value = self.acc()?;
                if let Some(n) = value.as_int32()
                    && let Some(next) = n.checked_add(1)
                {
                    self.set_acc(Value::from_i32(next))?;
                } else {
                    let result = ops::unary(&mut self.runtime, op, value)?;
                    self.set_acc(result)?;
                }
            }
            Op::Dec => {
                let value = self.acc()?;
                if let Some(n) = value.as_int32()
                    && let Some(next) = n.checked_sub(1)
                {
                    self.set_acc(Value::from_i32(next))?;
                } else {
                    let result = ops::unary(&mut self.runtime, op, value)?;
                    self.set_acc(result)?;
                }
            }
            Op::Neg
            | Op::Pos
            | Op::Not
            | Op::BitNot
            | Op::Typeof
            | Op::Void
            | Op::ToNumber
            | Op::ToString
            | Op::ToPropertyKey => {
                let value = self.acc()?;
                // OPT-03: caminho rápido para inteiros/booleanos imediatos.
                let fast = match op {
                    Op::BitNot => value.as_int32().map(|n| Value::from_i32(!n)),
                    Op::Neg => match value.as_int32() {
                        Some(0) => Some(Value::from_f64(-0.0)),
                        Some(n) => n.checked_neg().map(Value::from_i32),
                        None => None,
                    },
                    Op::Not => {
                        if let Some(b) = value.as_bool() {
                            Some(Value::from_bool(!b))
                        } else {
                            value.as_int32().map(|n| Value::from_bool(n == 0))
                        }
                    }
                    _ => None,
                };
                if let Some(result) = fast {
                    self.set_acc(result)?;
                } else {
                    let result = ops::unary(&mut self.runtime, op, value)?;
                    self.set_acc(result)?;
                }
            }
            Op::Jump => self.jump(pc, args[0])?,
            Op::JumpIfFalse => {
                let value = self.acc()?;
                if !self.runtime.coerce_boolean(value) {
                    self.jump(pc, args[0])?;
                }
            }
            Op::JumpIfTrue => {
                let value = self.acc()?;
                if self.runtime.coerce_boolean(value) {
                    self.jump(pc, args[0])?;
                }
            }
            Op::JumpIfNullish => {
                let value = self.acc()?;
                if value.is_null() || value.is_undefined() {
                    self.jump(pc, args[0])?;
                }
            }
            Op::JumpIfNotUndefined => {
                if !self.acc()?.is_undefined() {
                    self.jump(pc, args[0])?;
                }
            }
            Op::Throw => {
                let value = self.acc()?;
                return Err(RuntimeError::Thrown(value));
            }
            Op::Return => {
                let value = self.acc()?;
                let (is_construct, this, info) = {
                    let frame = self.frame()?;
                    (frame.is_construct, frame.this(), frame.function().clone())
                };
                let result = if is_construct {
                    let is_object = {
                        let rt = &self.runtime;
                        rt.is_object_like(value) || rt.is_function(value)
                    };
                    if is_object {
                        value
                    } else if info.is_derived_constructor && this.is_empty() {
                        return Err(RuntimeError::ReferenceError(
                            "construtor derivado deve chamar super()".to_string(),
                        ));
                    } else if this.is_empty() || this.is_undefined() {
                        value
                    } else {
                        this
                    }
                } else {
                    value
                };
                return self.finish_frame(result);
            }
            Op::CreateClosure => {
                let index = args[0] as usize;
                let info = {
                    let frame = self.frame()?;
                    frame
                        .function()
                        .functions
                        .get(index)
                        .cloned()
                        .ok_or_else(|| {
                            RuntimeError::InvalidBytecode(format!(
                                "função {index} fora da faixa em pc {pc}"
                            ))
                        })?
                };
                let function = self.create_closure(info)?;
                self.set_acc(function)?;
            }
            Op::Yield => {
                let value = self.acc()?;
                let Some(frame) = self.stack.pop() else {
                    return Err(RuntimeError::MissingFrame);
                };
                let generator = frame.generator();
                if generator.is_undefined() {
                    return Err(RuntimeError::TypeError("yield fora de gerador".to_string()));
                }
                if let Some(cell) = generator.as_cell()
                    && let Some(state) = self.runtime.generators.get_mut(&cell)
                {
                    state.frame = Some(frame);
                    state.running = false;
                } else {
                    return Err(RuntimeError::TypeError("gerador inválido".to_string()));
                }
                let result = crate::generator::make_iter_result(&mut self.runtime, value, false)?;
                return Ok(Some(result));
            }
            other => {
                crate::vm_ops::execute(self, pc, other, args)?;
            }
        }
        Ok(None)
    }

    pub(crate) fn finish_frame(&mut self, value: Value) -> Result<Option<Value>, RuntimeError> {
        let Some(frame) = self.stack.pop() else {
            return Err(RuntimeError::MissingFrame);
        };
        let mut value = value;
        // Valores imediatos (números, booleanos, `undefined`) não precisam de raiz.
        let mut value_guard = if value.as_cell().is_some() {
            Some(self.runtime.roots.pin(value))
        } else {
            None
        };
        if crate::object::is_object_like(&self.runtime, frame.module_placeholder)
            && !frame.module_placeholder.is_undefined()
        {
            crate::module::merge_exports(&mut self.runtime, value, frame.module_placeholder)?;
            value = frame.module_placeholder;
            value_guard = Some(self.runtime.roots.pin(value));
        }
        let nested_root = frame.nested_root;
        if nested_root {
            let generator = frame.generator();
            let is_generator = !generator.is_undefined()
                && crate::object::hidden_get(&self.runtime, generator, "gen") == Some(Value::TRUE);
            self.stack.recycle(frame);
            if is_generator {
                if let Some(cell) = generator.as_cell()
                    && let Some(state) = self.runtime.generators.get_mut(&cell)
                {
                    state.frame = None;
                    state.done = true;
                    state.running = false;
                }
                let result = crate::generator::make_iter_result(&mut self.runtime, value, true)?;
                drop(value_guard);
                return Ok(Some(result));
            }
            drop(value_guard);
            return Ok(Some(value));
        }
        let mut derived_fields = Value::UNDEFINED;
        if let Some(caller) = self.stack.top_mut() {
            caller.set_accumulator(value);
            if caller.pending_super {
                caller.set_this(value);
                caller.pending_super = false;
                derived_fields = caller.internal(crate::stack::INTERNAL_RESERVED);
                caller.set_internal(crate::stack::INTERNAL_RESERVED, Value::UNDEFINED);
            }
            if caller.pending_setter {
                let pending = caller.internal(crate::stack::INTERNAL_PENDING);
                caller.set_accumulator(pending);
                caller.pending_setter = false;
            }
        }
        if crate::object::is_callable(&self.runtime, derived_fields) {
            let _ = self.invoke_callable(derived_fields, value, &[], false)?;
        }
        if let Some(caller) = self.stack.top_mut() {
            caller.set_accumulator(value);
        }
        self.stack.recycle(frame);
        drop(value_guard);
        Ok(None)
    }

    fn handle_error(&mut self, error: RuntimeError) -> Result<Option<Value>, RuntimeError> {
        let value = match error {
            RuntimeError::Thrown(value) => value,
            RuntimeError::TypeError(message) => {
                crate::builtins::new_error(&mut self.runtime, ErrorKind::TypeError, &message)?
            }
            RuntimeError::ReferenceError(message) => {
                crate::builtins::new_error(&mut self.runtime, ErrorKind::ReferenceError, &message)?
            }
            RuntimeError::RangeError(message) => {
                crate::builtins::new_error(&mut self.runtime, ErrorKind::RangeError, &message)?
            }
            RuntimeError::SyntaxError(message) => {
                crate::builtins::new_error(&mut self.runtime, ErrorKind::SyntaxError, &message)?
            }
            other => return Err(other),
        };
        self.dispatch_throw(value)
    }

    pub(crate) fn dispatch_throw_for_generator(
        &mut self,
        value: Value,
    ) -> Result<Option<Value>, RuntimeError> {
        self.dispatch_throw(value)
    }

    fn dispatch_throw(&mut self, value: Value) -> Result<Option<Value>, RuntimeError> {
        let guard = self.runtime.roots.pin(value);
        let mut trace: Vec<String> = Vec::new();
        loop {
            let Some(frame) = self.stack.top() else {
                let (name, message) = self.describe_thrown(value);
                drop(guard);
                return Err(RuntimeError::Uncaught {
                    name,
                    message,
                    stack: trace,
                });
            };
            let fault = frame.fault_pc;
            let entry = frame
                .function()
                .exceptions
                .iter()
                .find(|entry| entry.start as usize <= fault && fault < entry.end as usize)
                .copied();
            if let Some(entry) = entry {
                let target = entry.env_depth.saturating_sub(1);
                let mut env_cell = frame.env();
                let mut depth = frame.scope_depth;
                while depth > target {
                    if let Some(cell) = env_cell {
                        env_cell = crate::env::parent_of(&self.runtime, cell);
                    }
                    depth -= 1;
                }
                let frame = self.stack.top_mut().ok_or_else(|| RuntimeError::MissingFrame)?;
                frame.set_env(env_cell);
                frame.scope_depth = depth;
                frame.set_accumulator(value);
                frame.set_pc(entry.handler as usize);
                drop(guard);
                return Ok(None);
            }
            let position = frame.function().position(fault as u32);
            let name = frame.function().name.clone();
            let line = match position {
                Some((line, column)) => format!("{name} ({line}:{column})"),
                None => name,
            };
            trace.push(line);
            let popped = self.stack.pop();
            let Some(popped) = popped else {
                continue;
            };
            if popped.nested_root && !self.stack.is_empty() {
                self.stack.recycle(popped);
                drop(guard);
                return Err(RuntimeError::Thrown(value));
            }
            if popped.nested_root {
                let (name, message) = self.describe_thrown(value);
                self.stack.recycle(popped);
                drop(guard);
                return Err(RuntimeError::Uncaught {
                    name,
                    message,
                    stack: trace,
                });
            }
            self.stack.recycle(popped);
        }
    }

    fn describe_thrown(&mut self, value: Value) -> (String, String) {
        if self.runtime.is_object_like(value) || self.runtime.is_function(value) {
            let name_key = atom_objects::PropertyKey::from_utf8("name");
            let message_key = atom_objects::PropertyKey::from_utf8("message");
            let name = match crate::object::get_property(&mut self.runtime, value, &name_key) {
                crate::object::PropertyLookup::Data(found) if !found.is_undefined() => self
                    .runtime
                    .coerce_string(found)
                    .ok()
                    .and_then(|text| self.runtime.string_text(text)),
                _ => None,
            };
            let message = match crate::object::get_property(&mut self.runtime, value, &message_key)
            {
                crate::object::PropertyLookup::Data(found) if !found.is_undefined() => self
                    .runtime
                    .coerce_string(found)
                    .ok()
                    .and_then(|text| self.runtime.string_text(text)),
                _ => None,
            };
            if name.is_some() || message.is_some() {
                return (
                    name.unwrap_or_else(|| "Error".to_string()),
                    message.unwrap_or_default(),
                );
            }
        }
        let text = self
            .runtime
            .coerce_string(value)
            .ok()
            .and_then(|text| self.runtime.string_text(text))
            .unwrap_or_else(|| format!("{value:?}"));
        (text, String::new())
    }

    #[inline]
    fn frame(&self) -> Result<&Frame, RuntimeError> {
        self.stack.top().ok_or_else(|| RuntimeError::MissingFrame)
    }

    #[inline]
    fn frame_mut(&mut self) -> Result<&mut Frame, RuntimeError> {
        self.stack.top_mut().ok_or_else(|| RuntimeError::MissingFrame)
    }

    #[inline]
    fn acc(&self) -> Result<Value, RuntimeError> {
        Ok(self.frame()?.accumulator())
    }

    #[inline]
    fn set_acc(&self, value: Value) -> Result<(), RuntimeError> {
        self.frame()?.set_accumulator(value);
        Ok(())
    }

    #[inline]
    fn read_register(&self, pc: usize, raw: u32) -> Result<Value, RuntimeError> {
        let register = raw as u16;
        self.frame()?
            .register(register)
            .ok_or_else(|| RuntimeError::InvalidRegister { pc, register })
    }

    #[inline]
    fn binary_op(&mut self, pc: usize, op: Op, raw: u32) -> Result<(), RuntimeError> {
        let register = raw as u16;
        let (left, right) = {
            let frame = self.frame()?;
            let left = frame
                .register(register)
                .ok_or_else(|| RuntimeError::InvalidRegister { pc, register })?;
            (left, frame.accumulator())
        };
        // OPT-03: Caminho rápido para inteiros de 32 bits sem coerção/boxing.
        if let (Some(a), Some(b)) = (left.as_int32(), right.as_int32()) {
            let fast = match op {
                Op::Add => a.checked_add(b).map(Value::from_i32),
                Op::Sub => a.checked_sub(b).map(Value::from_i32),
                Op::Mul => a.checked_mul(b).map(Value::from_i32),
                Op::Div => match a.checked_rem(b) {
                    Some(0) => a.checked_div(b).map(Value::from_i32),
                    _ => None,
                },
                Op::Mod => a.checked_rem(b).map(Value::from_i32),
                Op::Shl => Some(Value::from_i32(a << (b & 31))),
                Op::Shr => Some(Value::from_i32(a >> (b & 31))),
                Op::Ushr => Some(Value::from_f64(f64::from((a as u32) >> (b & 31)))),
                Op::Lt => Some(Value::from_bool(a < b)),
                Op::Le => Some(Value::from_bool(a <= b)),
                Op::Gt => Some(Value::from_bool(a > b)),
                Op::Ge => Some(Value::from_bool(a >= b)),
                Op::StrictEq | Op::Eq => Some(Value::from_bool(a == b)),
                Op::StrictNe | Op::Ne => Some(Value::from_bool(a != b)),
                Op::BitOr => Some(Value::from_i32(a | b)),
                Op::BitXor => Some(Value::from_i32(a ^ b)),
                Op::BitAnd => Some(Value::from_i32(a & b)),
                _ => None,
            };
            if let Some(val) = fast {
                self.set_acc(val)?;
                return Ok(());
            }
        }
        let result = ops::binary(&mut self.runtime, op, left, right)?;
        self.set_acc(result)?;
        Ok(())
    }

    #[inline]
    fn jump(&mut self, pc: usize, target: u32) -> Result<(), RuntimeError> {
        let target = target as usize;
        if target <= pc && self.runtime.profiler.enabled {
            let name = self.frame()?.function().name.clone();
            self.runtime.profiler.record_back_edge(&name);
        }
        let jit_enabled = self.jit.enabled;
        let ptr = {
            let frame = self.frame_mut()?;
            if target > frame.function().code.len() {
                return Err(RuntimeError::InvalidBytecode(format!(
                    "salto para {target} fora do código em pc {pc}"
                )));
            }
            frame.set_pc(target);
            (target <= pc
                && jit_enabled
                && frame.kind() == FrameKind::Interpreter
                && !frame.osr_disabled)
                .then(|| std::rc::Rc::as_ptr(frame.function()) as usize)
        };
        if let Some(ptr) = ptr {
            if !self.jit.osr_is_disabled(ptr, target as u32) {
                self.maybe_enter_osr(target as u32)?;
            }
        }
        Ok(())
    }
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}
