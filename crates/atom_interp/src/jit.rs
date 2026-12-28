//! Integração do JIT baseline e do OSR com o interpretador (OPT-05, OPT-07).
//!
//! O cache compila funções elegíveis na primeira chamada e executa o código
//! nativo apenas quando os argumentos são inteiros. Laços quentes podem ser
//! promovidos por On-Stack Replacement a partir do cabeçalho do laço. Qualquer
//! opcode fora do subconjunto suportado, argumento não inteiro, overflow ou
//! deopt cai de volta no interpretador com o frame reconstruído.

use std::collections::HashMap;
use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_jit::{
    CompiledJitFunction, ExitValueKind, JIT_EMPTY_SENTINEL, JitCallFailure, JitCallTarget,
    JitCompiler, JitExecOutcome, JitHost, JitHostAbort, JitHostRuntime,
};
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::interp::Interpreter;
use crate::stack::FrameKind;

/// Último alvo de chamada direta (cache monomórfico por valor de callee).
#[derive(Clone)]
struct DirectTarget {
    callee_bits: u64,
    info: Rc<FunctionInfo>,
    compiled: Rc<CompiledJitFunction>,
    fn_ctx: u64,
}

/// Execuções do corpo antes de tentar compilar uma região OSR.
const OSR_THRESHOLD: u32 = 64;

/// Profundidade máxima de chamadas diretas JIT→JIT (usa a pilha nativa).
const MAX_DIRECT_DEPTH: usize = 256;

/// Contadores da integração JIT para diagnóstico e testes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JitStats {
    pub compiled: u64,
    pub executed: u64,
    pub fallbacks: u64,
    pub osr_compiled: u64,
    pub osr_executed: u64,
}

struct JitEntry {
    function: Rc<FunctionInfo>,
    compiled: Option<Rc<CompiledJitFunction>>,
}

enum OsrState {
    Warming,
    Compiled(Rc<CompiledJitFunction>),
    Disabled,
}

struct OsrEntry {
    function: Rc<FunctionInfo>,
    hits: u32,
    state: OsrState,
}

enum OsrAction {
    None,
    Quiet,
    Compile,
    Run(Rc<CompiledJitFunction>),
}

pub(crate) struct JitCache {
    enabled: bool,
    compiler: JitCompiler,
    entries: HashMap<usize, JitEntry>,
    osr: HashMap<(usize, u32), OsrEntry>,
    /// Último alvo de OSR desabilitado: evita consultar o `HashMap` a cada
    /// salto de retorno de um laço que não pode ser promovido.
    osr_quiet: Option<(usize, u32)>,
    /// Último resultado de `compiled_for` (cache monomórfico por função).
    last_compiled: Option<(usize, Rc<FunctionInfo>, Option<Rc<CompiledJitFunction>>)>,
    last_call: Option<DirectTarget>,
    fn_ctxs: Vec<(Rc<FunctionInfo>, Option<CellId>)>,
    fn_ctx_map: HashMap<(usize, Option<CellId>), u64>,
    direct_depth: usize,
    stats: JitStats,
}

impl JitCache {
    pub(crate) fn new() -> Self {
        let disabled = std::env::var("ATOM_NO_JIT")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        Self {
            enabled: !disabled,
            compiler: JitCompiler::new(),
            entries: HashMap::new(),
            osr: HashMap::new(),
            osr_quiet: None,
            last_compiled: None,
            last_call: None,
            fn_ctxs: Vec::new(),
            fn_ctx_map: HashMap::new(),
            direct_depth: 0,
            stats: JitStats::default(),
        }
    }

    fn last_call_for(&self, callee_bits: u64) -> Option<DirectTarget> {
        match &self.last_call {
            Some(target) if target.callee_bits == callee_bits => Some(target.clone()),
            _ => None,
        }
    }

    fn remember_call(&mut self, target: DirectTarget) {
        self.last_call = Some(target);
    }

    fn intern_fn_ctx(&mut self, info: &Rc<FunctionInfo>, env: Option<CellId>) -> u64 {
        let key = (Rc::as_ptr(info) as usize, env);
        if let Some(handle) = self.fn_ctx_map.get(&key) {
            return *handle;
        }
        let handle = self.fn_ctxs.len() as u64 + 1;
        self.fn_ctxs.push((info.clone(), env));
        self.fn_ctx_map.insert(key, handle);
        handle
    }

    fn compiled_for(&mut self, function: &Rc<FunctionInfo>) -> Option<Rc<CompiledJitFunction>> {
        let key = Rc::as_ptr(function) as usize;
        if let Some((cached_key, cached_function, compiled)) = &self.last_compiled
            && *cached_key == key
            && Rc::ptr_eq(cached_function, function)
        {
            return compiled.clone();
        }
        let compiled = if let Some(entry) = self.entries.get(&key)
            && Rc::ptr_eq(&entry.function, function)
        {
            entry.compiled.clone()
        } else {
            let compiled = match self.compiler.compile_baseline(function) {
                Ok(code) => {
                    self.stats.compiled += 1;
                    Some(Rc::new(code))
                }
                Err(_) => {
                    self.stats.fallbacks += 1;
                    None
                }
            };
            self.entries.insert(
                key,
                JitEntry {
                    function: function.clone(),
                    compiled: compiled.clone(),
                },
            );
            compiled
        };
        self.last_compiled = Some((key, function.clone(), compiled.clone()));
        compiled
    }
}

/// Host seguro do JIT para o interpretador.
struct InterpJitHost<'a> {
    interp: &'a mut Interpreter,
    error: Option<RuntimeError>,
}

impl JitHost for InterpJitHost<'_> {
    fn resolve_name(&mut self, fn_ctx: u64, index: u32) -> Result<(u64, bool), JitHostAbort> {
        let result = if fn_ctx == 0 {
            self.interp.jit_load_name(index)
        } else {
            self.interp.jit_resolve_name_by_ctx(fn_ctx, index)
        };
        match result {
            Ok((value, cacheable)) => Ok((value.to_bits(), cacheable)),
            Err(error) => {
                self.error = Some(error);
                Err(JitHostAbort)
            }
        }
    }

    fn call(
        &mut self,
        callee_bits: u64,
        this_bits: u64,
        args: &[i64],
        out: &mut i64,
    ) -> Result<(), JitCallFailure> {
        let callee = match Value::from_bits(callee_bits) {
            Ok(value) => value,
            Err(_) => {
                self.error = Some(RuntimeError::TypeError(
                    "valor de chamada inválido".to_string(),
                ));
                return Err(JitCallFailure::Abort);
            }
        };
        let this = match Value::from_bits(this_bits) {
            Ok(value) => value,
            Err(_) => {
                self.error = Some(RuntimeError::TypeError(
                    "valor de this inválido".to_string(),
                ));
                return Err(JitCallFailure::Abort);
            }
        };
        match self.interp.try_call_jit_direct_raw(callee, this, args) {
            Ok(Some(number)) => {
                *out = i64::from(number);
                return Ok(());
            }
            Ok(None) => {}
            Err(error) => {
                self.error = Some(error);
                return Err(JitCallFailure::Abort);
            }
        }
        let values: Vec<Value> = args
            .iter()
            .map(|raw| Value::from_i32(*raw as i32))
            .collect();
        match self.interp.invoke_callable_from_jit(callee, this, &values) {
            Ok(value) => match value.as_int32() {
                Some(number) => {
                    *out = i64::from(number);
                    Ok(())
                }
                None => Err(JitCallFailure::Fallback),
            },
            Err(error) => {
                self.error = Some(error);
                Err(JitCallFailure::Abort)
            }
        }
    }

    fn lookup_call(&mut self, callee_bits: u64) -> Option<JitCallTarget> {
        let callee = Value::from_bits(callee_bits).ok()?;
        let target = self.interp.direct_target_for(callee_bits, callee)?;
        let compiled = &target.compiled;
        let frame_size = (((compiled.register_count * 8) + 15) & !15) as u32;
        let arg_disp = ((1 + usize::from(target.info.reg_count)) * 8) as u32;
        Some(JitCallTarget {
            entry: compiled.entry_ptr(),
            data_ptr: compiled.data_ptr() as u64,
            frame_size,
            arg_disp,
            fn_ctx: target.fn_ctx,
        })
    }
}

fn i64_to_value(raw: i64) -> Value {
    if raw == JIT_EMPTY_SENTINEL {
        return Value::EMPTY;
    }
    match i32::try_from(raw) {
        Ok(value) => Value::from_i32(value),
        Err(_) => Value::from_f64(raw as f64),
    }
}

impl Interpreter {
    /// Resolve `LoadName` para o JIT: lê o nome pelo escopo léxico/global.
    pub(crate) fn jit_load_name(&mut self, index: u32) -> Result<(Value, bool), RuntimeError> {
        let function = self.current_function()?;
        let units = crate::vm_ops::constant_units_of(&function, 0, index)?;
        match crate::vm_ops::resolve_name(self, units)? {
            crate::vm_ops::NameResolution::Binding(_, snapshot) => Ok((snapshot.value, true)),
            crate::vm_ops::NameResolution::Object { object, key } => {
                crate::vm_ops::get_property_value(self, object, &key).map(|value| (value, false))
            }
            crate::vm_ops::NameResolution::Unbound => Err(RuntimeError::ReferenceError(format!(
                "{} is not defined",
                String::from_utf16_lossy(units)
            ))),
        }
    }

    /// Resolve `LoadName` para código JIT sem frame JS, usando a função e o
    /// ambiente do closure diretamente.
    pub(crate) fn jit_resolve_name_in(
        &mut self,
        function: &Rc<FunctionInfo>,
        env: Option<CellId>,
        index: u32,
    ) -> Result<(Value, bool), RuntimeError> {
        let units = crate::vm_ops::constant_units_of(function, 0, index)?;
        let resolution = match env.or(self.runtime.global_env) {
            Some(start) => crate::vm_ops::resolve_name_from(self, start, units)?,
            None => crate::vm_ops::NameResolution::Unbound,
        };
        match resolution {
            crate::vm_ops::NameResolution::Binding(_, snapshot) => Ok((snapshot.value, true)),
            crate::vm_ops::NameResolution::Object { object, key } => {
                crate::vm_ops::get_property_value(self, object, &key).map(|value| (value, false))
            }
            crate::vm_ops::NameResolution::Unbound => Err(RuntimeError::ReferenceError(format!(
                "{} is not defined",
                String::from_utf16_lossy(units)
            ))),
        }
    }

    /// Resolve um handle de contexto de nome registrado no `JitCache`.
    pub(crate) fn jit_resolve_name_by_ctx(
        &mut self,
        handle: u64,
        index: u32,
    ) -> Result<(Value, bool), RuntimeError> {
        let Some((info, env)) = handle
            .checked_sub(1)
            .and_then(|slot| self.jit.fn_ctxs.get(slot as usize))
            .map(|(info, env)| (info.clone(), *env))
        else {
            return Err(RuntimeError::ReferenceError(
                "contexto de nome inválido".to_string(),
            ));
        };
        self.jit_resolve_name_in(&info, env, index)
    }

    /// Resolve o alvo de chamada direta e registra o handle de contexto.
    fn direct_target_for(&mut self, callee_bits: u64, function: Value) -> Option<DirectTarget> {
        if !self.jit.enabled {
            return None;
        }
        if let Some(target) = self.jit.last_call_for(callee_bits) {
            return Some(target);
        }
        let info = crate::object::function_info(&self.runtime, function)?;
        if info.is_constructor
            || info.is_derived_constructor
            || info.is_generator
            || info.is_async
            || info.is_module
            || info.has_env
            || info.uses_arguments
            || info.is_named_expression
        {
            return None;
        }
        let compiled = self.jit.compiled_for(&info)?;
        let env = self.read_closure_env(function);
        let fn_ctx = self.jit.intern_fn_ctx(&info, env);
        let target = DirectTarget {
            callee_bits,
            info,
            compiled,
            fn_ctx,
        };
        self.jit.remember_call(target.clone());
        Some(target)
    }

    /// Etapa B: chama um filho JS já compilado direto no código nativo, sem
    /// criar frame JS no interpretador. Usa cache monomórfico do último alvo,
    /// buffer de `regs` na pilha e contexto de nome próprio.
    fn try_call_jit_direct_raw(
        &mut self,
        function: Value,
        _this: Value,
        args: &[i64],
    ) -> Result<Option<i32>, RuntimeError> {
        if !self.jit.enabled {
            return Ok(None);
        }
        let callee_bits = function.to_bits();
        let Some(target) = self.direct_target_for(callee_bits, function) else {
            return Ok(None);
        };
        let arg_count = target.compiled.arg_slots;
        if arg_count > args.len() {
            return Ok(None);
        }
        if args[..arg_count]
            .iter()
            .any(|raw| i32::try_from(*raw).is_err())
        {
            return Ok(None);
        }
        let reg_count = usize::from(target.info.reg_count);
        let slot_count = target.compiled.register_count;
        let mut stack_regs = [0i64; 64];
        let mut heap_regs: Vec<i64> = Vec::new();
        let regs: &mut [i64] = if slot_count <= stack_regs.len() {
            &mut stack_regs[..slot_count]
        } else {
            heap_regs.resize(slot_count, 0);
            &mut heap_regs[..]
        };
        for index in 0..arg_count {
            regs[1 + reg_count + index] = args[index];
        }
        if self.jit.direct_depth >= MAX_DIRECT_DEPTH {
            return Err(RuntimeError::StackOverflow);
        }
        self.jit.direct_depth += 1;
        let compiled = target.compiled.clone();
        let outcome = if compiled.uses_runtime {
            let compiler =
                std::mem::replace(&mut self.jit.compiler, JitCompiler::with_force_deopt(false));
            let ran = {
                let mut host = InterpJitHost {
                    interp: self,
                    error: None,
                };
                let outcome = JitHostRuntime::with(&mut host as &mut dyn JitHost, |table| {
                    compiler.execute_with_runtime_ctx(&compiled, regs, table, target.fn_ctx)
                });
                (outcome, host.error.take())
            };
            self.jit.compiler = compiler;
            let (outcome, error) = ran;
            if let Some(error) = error {
                self.jit.direct_depth -= 1;
                return Err(error);
            }
            outcome
        } else {
            self.jit.compiler.execute(&compiled, regs)
        };
        self.jit.direct_depth -= 1;
        if regs[0] == 0
            && let JitExecOutcome::Returned(ret) = outcome
            && let Ok(number) = i32::try_from(ret)
        {
            self.jit.stats.executed += 1;
            return Ok(Some(number));
        }
        self.jit.stats.fallbacks += 1;
        Ok(None)
    }

    /// Estatísticas acumuladas do JIT.
    pub fn jit_stats(&self) -> JitStats {
        self.jit.stats
    }

    /// Tenta executar o frame do topo pelo JIT. Retorna `None` para continuar
    /// no interpretador, ou `Some(resultado)` quando o frame terminou.
    pub(crate) fn try_jit_top_frame(&mut self) -> Result<Option<Option<Value>>, RuntimeError> {
        if !self.jit.enabled {
            return Ok(None);
        }
        let Some(frame) = self.stack.top() else {
            return Ok(None);
        };
        if frame.pc() != 0 || frame.kind() != FrameKind::Interpreter {
            return Ok(None);
        }
        let function = frame.function();
        if function.is_constructor
            || function.is_derived_constructor
            || function.is_generator
            || function.is_async
            || function.is_module
        {
            return Ok(None);
        }
        let reg_count = usize::from(function.reg_count);
        let Some(compiled) = self.jit.compiled_for(function) else {
            return Ok(None);
        };
        let arg_count = compiled.arg_slots;
        let register_count = compiled.register_count;
        // Registradores em buffer da pilha nativa para funções pequenas.
        let mut small = [0i64; 32];
        let mut large;
        let regs: &mut [i64] = if register_count <= small.len() {
            &mut small[..register_count]
        } else {
            large = vec![0i64; register_count];
            large.as_mut_slice()
        };
        for index in 0..arg_count {
            let value = self.load_argument(index as u32)?;
            if !value.is_int32() {
                self.jit.stats.fallbacks += 1;
                return Ok(None);
            }
            regs[1 + reg_count + index] = i64::from(value.as_int32().unwrap_or(0));
        }
        let outcome = if compiled.uses_runtime {
            // O host empresta o interpretador inteiro; o compilador sai por
            // empréstimo temporário (só carrega `force_deopt`).
            let force_deopt = self.jit.compiler.force_deopt;
            let compiler =
                std::mem::replace(&mut self.jit.compiler, JitCompiler::with_force_deopt(false));
            let outcome = {
                let mut host = InterpJitHost {
                    interp: self,
                    error: None,
                };
                let outcome = JitHostRuntime::with(&mut host as &mut dyn JitHost, |table| {
                    compiler.execute_with_runtime_ctx(&compiled, &mut *regs, table, 0)
                });
                (outcome, host.error.take())
            };
            let (outcome, error) = outcome;
            self.jit.compiler = compiler;
            self.jit.compiler.force_deopt = force_deopt;
            if let Some(error) = error {
                return Err(error);
            }
            outcome
        } else {
            self.jit.compiler.execute(&compiled, &mut *regs)
        };
        match outcome {
            JitExecOutcome::Returned(ret) if regs[0] == 0 => {
                self.jit.stats.executed += 1;
                let value = Value::from_f64(ret as f64);
                Ok(Some(self.finish_frame(value)?))
            }
            _ => {
                self.jit.stats.fallbacks += 1;
                Ok(None)
            }
        }
    }

    /// Conta um salto de retorno e, ao atingir o limiar, tenta entrar no OSR
    /// para o cabeçalho `target`. O `pc` do frame já deve apontar para o alvo.
    pub(crate) fn maybe_enter_osr(&mut self, target: u32) -> Result<(), RuntimeError> {
        if !self.jit.enabled {
            return Ok(());
        }
        let Some(frame) = self.stack.top() else {
            return Ok(());
        };
        if frame.kind() != FrameKind::Interpreter || frame.pc() != target as usize {
            return Ok(());
        }
        let ptr = Rc::as_ptr(frame.function()) as usize;
        if self.jit.osr_quiet == Some((ptr, target)) {
            return Ok(());
        }
        let function = frame.function().clone();
        let key = (ptr, target);
        let action = match self.jit.osr.get_mut(&key) {
            Some(entry) if Rc::ptr_eq(&entry.function, &function) => match entry.state {
                OsrState::Disabled => OsrAction::Quiet,
                OsrState::Compiled(ref compiled) => OsrAction::Run(compiled.clone()),
                OsrState::Warming => {
                    entry.hits = entry.hits.saturating_add(1);
                    if entry.hits >= OSR_THRESHOLD {
                        OsrAction::Compile
                    } else {
                        OsrAction::None
                    }
                }
            },
            _ => {
                self.jit.osr.insert(
                    key,
                    OsrEntry {
                        function: function.clone(),
                        hits: 1,
                        state: OsrState::Warming,
                    },
                );
                OsrAction::None
            }
        };
        match action {
            OsrAction::None => Ok(()),
            OsrAction::Quiet => {
                self.jit.osr_quiet = Some(key);
                Ok(())
            }
            OsrAction::Compile => match self.jit.compiler.compile_osr(&function, target as usize) {
                Ok(code) => {
                    let compiled = Rc::new(code);
                    self.jit.stats.osr_compiled += 1;
                    self.jit.osr.insert(
                        key,
                        OsrEntry {
                            function,
                            hits: 0,
                            state: OsrState::Compiled(compiled.clone()),
                        },
                    );
                    self.run_osr(key, &compiled)
                }
                Err(_) => {
                    self.jit.stats.fallbacks += 1;
                    self.jit.osr.insert(
                        key,
                        OsrEntry {
                            function,
                            hits: 0,
                            state: OsrState::Disabled,
                        },
                    );
                    Ok(())
                }
            },
            OsrAction::Run(compiled) => self.run_osr(key, &compiled),
        }
    }

    fn disable_osr(&mut self, key: (usize, u32)) {
        if let Some(entry) = self.jit.osr.get_mut(&key) {
            entry.state = OsrState::Disabled;
        }
        self.jit.osr_quiet = Some(key);
    }

    fn run_osr(
        &mut self,
        key: (usize, u32),
        compiled: &Rc<CompiledJitFunction>,
    ) -> Result<(), RuntimeError> {
        let Some(meta) = compiled.osr_meta.as_ref() else {
            self.disable_osr(key);
            return Ok(());
        };
        let mut regs = vec![0i64; compiled.register_count];
        let mut valid = true;
        {
            let Some(frame) = self.stack.top() else {
                return Ok(());
            };
            if frame.kind() != FrameKind::Interpreter {
                return Ok(());
            }
            let reg_count = usize::from(frame.function().reg_count);
            if compiled.register_count <= 1 + reg_count
                || compiled.acc_slot >= compiled.register_count
            {
                valid = false;
            }
            if valid {
                for &register in &meta.entry_regs {
                    let Some(value) = frame.register(register) else {
                        valid = false;
                        break;
                    };
                    let Some(number) = value.as_int32() else {
                        valid = false;
                        break;
                    };
                    regs[1 + usize::from(register)] = i64::from(number);
                }
            }
            if valid && meta.acc_live_in {
                match frame.accumulator().as_int32() {
                    Some(number) => regs[compiled.acc_slot] = i64::from(number),
                    None => valid = false,
                }
            }
        }
        if !valid {
            self.disable_osr(key);
            return Ok(());
        }
        let outcome = self.jit.compiler.execute(compiled, &mut regs);
        let mut disable = false;
        match outcome {
            JitExecOutcome::OsrExit {
                resume_pc,
                value_kind,
                deoptimized,
            } => {
                let Some(frame) = self.stack.top_mut() else {
                    return Ok(());
                };
                let site = meta.live_at(resume_pc);
                if site.is_none() && (resume_pc as usize) < frame.function().code.len() {
                    disable = true;
                }
                if let Some(site) = site {
                    for &register in &site.live_regs {
                        if meta.entry_regs.contains(&register)
                            || meta.written_regs.contains(&register)
                        {
                            let raw = regs.get(1 + usize::from(register)).copied().unwrap_or(0);
                            if !frame.set_register(register, i64_to_value(raw)) {
                                disable = true;
                            }
                        }
                    }
                }
                match value_kind {
                    ExitValueKind::Int32 => {
                        let raw = regs.get(compiled.acc_slot).copied().unwrap_or(0);
                        frame.set_accumulator(i64_to_value(raw));
                    }
                    ExitValueKind::Bool => {
                        let raw = regs.get(compiled.acc_slot).copied().unwrap_or(0);
                        frame.set_accumulator(Value::from_bool(raw != 0));
                    }
                    ExitValueKind::None => {}
                }
                frame.set_pc(resume_pc as usize);
                self.jit.stats.osr_executed += 1;
                if deoptimized {
                    self.jit.stats.fallbacks += 1;
                }
            }
            JitExecOutcome::Returned(_) => {
                self.jit.stats.fallbacks += 1;
                disable = true;
            }
            JitExecOutcome::Deopt { resume_pc } => {
                if let Some(frame) = self.stack.top_mut() {
                    frame.set_pc(resume_pc as usize);
                }
                self.jit.stats.fallbacks += 1;
                disable = true;
            }
            JitExecOutcome::Unsupported(_) => {
                self.jit.stats.fallbacks += 1;
                disable = true;
            }
        }
        if disable {
            self.disable_osr(key);
        }
        Ok(())
    }
}
