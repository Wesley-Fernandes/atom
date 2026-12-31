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
    JitCompiler, JitExecOutcome, JitHost, JitHostAbort, JitHostRuntime, SlotKind,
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

/// Classificação única dos argumentos para a assinatura do JIT.
///
/// Argumentos ausentes chegam como `undefined` e caem em `SlotKind::Value`.
#[inline]
pub(crate) fn jit_arg_kind(value: Value) -> SlotKind {
    if value.is_int32() {
        SlotKind::Int32
    } else if value.as_bool().is_some() {
        SlotKind::Bool
    } else {
        SlotKind::Value
    }
}

fn args_match_compiled(compiled: &CompiledJitFunction, args: &[Value]) -> bool {
    let required = compiled.arg_slots;
    args.len() >= required
        && args
            .iter()
            .take(required)
            .zip(compiled.arg_kinds.iter())
            .all(|(value, kind)| jit_arg_kind(*value) == *kind)
}

/// Execuções do corpo antes de tentar compilar uma região OSR.
const OSR_THRESHOLD: u32 = 64;

/// Profundidade máxima de chamadas diretas JIT→JIT (usa a pilha nativa).
const MAX_DIRECT_DEPTH: usize = 256;

/// Argumentos que cabem em buffers da pilha nativa sem alocar `Vec`.
const INLINE_JIT_ARGS: usize = 8;

/// Quantas assinaturas especializadas cada função mantém antes de cair na
/// versão genérica `Value`.
const MAX_SIGNATURE_VARIANTS: usize = 2;

/// Contadores da integração JIT para diagnóstico e testes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JitStats {
    pub compiled: u64,
    /// Tentativas de compilação, inclusive as que falham (a falha fica em cache).
    pub compile_attempts: u64,
    pub executed: u64,
    pub fallbacks: u64,
    pub osr_compiled: u64,
    pub osr_executed: u64,
}

struct JitVariant {
    arg_kinds: Rc<[SlotKind]>,
    compiled: Option<Rc<CompiledJitFunction>>,
}

struct JitEntry {
    function: Rc<FunctionInfo>,
    variants: Vec<JitVariant>,
    generic_only: bool,
    /// Função que falhou seguidamente no JIT fica fora dele.
    disabled: bool,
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

/// Entrada do cache rápido de entrada de função (uma por slot, indexado pelo
/// ponteiro da função). Evita `HashMap`, clone de `Rc` e varredura do bytecode
/// a cada chamada JS.
struct FastEntry {
    ptr: usize,
    /// Número de argumentos lidos pela função; `u32::MAX` marca função que
    /// nunca entra no JIT (flags incompatíveis ou compilação que falhou).
    required: u32,
    /// Tipos de argumento comprimidos (2 bits cada, até 8 argumentos).
    kinds_bits: u32,
    compiled: Option<Rc<CompiledJitFunction>>,
    /// `true` quando `compiled` já foi resolvido para `kinds_bits`.
    probed: bool,
    /// Execuções nativas seguidas que caíram no interpretador.
    fail_streak: u16,
}

fn pack_kinds(kinds: &[SlotKind]) -> Option<u32> {
    if kinds.len() > INLINE_JIT_ARGS {
        return None;
    }
    let mut bits = 0u32;
    for (index, kind) in kinds.iter().enumerate() {
        bits |= (*kind as u32) << (index * 2);
    }
    Some(bits)
}

fn kinds_fit(bits: u32, kinds: &[SlotKind]) -> bool {
    if kinds.len() > INLINE_JIT_ARGS {
        return false;
    }
    kinds
        .iter()
        .enumerate()
        .all(|(index, kind)| (bits >> (index * 2)) & 3 == *kind as u32)
}

const FAST_SETS: usize = 256;
const FAST_WAYS: usize = 4;
const FAST_CACHE_SIZE: usize = FAST_SETS * FAST_WAYS;
const FAST_REJECT: u32 = u32::MAX;

/// Falhas seguidas na execução nativa desligam o JIT para a função.
const MAX_JIT_FALLBACK_STREAK: u32 = 4;

/// Cache direto de cabeçalhos de laço que já ficaram fora do OSR.
const OSR_DISABLED_SLOTS: usize = 128;

pub(crate) struct JitCache {
    pub(crate) enabled: bool,
    compiler: JitCompiler,
    entries: HashMap<usize, JitEntry>,
    /// Cache direto para `try_jit_top_frame`.
    fast: [Option<FastEntry>; FAST_CACHE_SIZE],
    /// Mantém vivas as funções cujo ponteiro está no cache rápido.
    live_fns: Vec<Rc<FunctionInfo>>,
    /// Cabeçalhos de laço desligados do OSR (checagem sem `HashMap`).
    osr_disabled: [Option<(usize, u32)>; OSR_DISABLED_SLOTS],
    osr: HashMap<(usize, u32), OsrEntry>,
    /// Último alvo de OSR desabilitado: evita consultar o `HashMap` a cada
    /// salto de retorno de um laço que não pode ser promovido.
    osr_quiet: Option<(usize, u32)>,
    /// Último resultado de `compiled_for` (cache monomórfico por função).
    last_compiled: Option<(
        usize,
        Rc<FunctionInfo>,
        Rc<[SlotKind]>,
        Option<Rc<CompiledJitFunction>>,
    )>,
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
            fast: std::array::from_fn(|_| None),
            live_fns: Vec::new(),
            osr_disabled: std::array::from_fn(|_| None),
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

    fn last_call_for(&self, callee_bits: u64, args: &[Value]) -> Option<DirectTarget> {
        match &self.last_call {
            Some(target)
                if target.callee_bits == callee_bits
                    && !target.compiled.uses_property
                    && args_match_compiled(&target.compiled, args) =>
            {
                Some(target.clone())
            }
            _ => None,
        }
    }

    fn remember_call(&mut self, target: DirectTarget) {
        self.last_call = Some(target);
    }

    fn fast_slot(ptr: usize) -> usize {
        let hash = (ptr >> 4).wrapping_mul(0x9E37_79B1);
        ((hash >> 16) & (FAST_SETS - 1)) * FAST_WAYS
    }

    fn fast_get(&self, ptr: usize) -> Option<&FastEntry> {
        let base = Self::fast_slot(ptr);
        self.fast[base..base + FAST_WAYS]
            .iter()
            .flatten()
            .find(|entry| entry.ptr == ptr)
    }

    fn fast_put(&mut self, entry: FastEntry) {
        let base = Self::fast_slot(entry.ptr);
        let ways = &mut self.fast[base..base + FAST_WAYS];
        for way in ways.iter_mut() {
            if way.as_ref().is_some_and(|slot| slot.ptr == entry.ptr) {
                *way = Some(entry);
                return;
            }
        }
        for way in ways.iter_mut() {
            if way.is_none() {
                *way = Some(entry);
                return;
            }
        }
        let victim = (entry.ptr.wrapping_mul(0x9E37_79B9) >> 5) % FAST_WAYS;
        ways[victim] = Some(entry);
    }

    fn note_live(&mut self, function: &Rc<FunctionInfo>) {
        self.live_fns.push(function.clone());
    }

    fn osr_disabled_slot(ptr: usize, target: u32) -> usize {
        ((ptr >> 4) ^ (target as usize).wrapping_mul(0x9E37_79B9)) & (OSR_DISABLED_SLOTS - 1)
    }

    #[inline]
    pub(crate) fn osr_is_disabled(&self, ptr: usize, target: u32) -> bool {
        let key = (ptr, target);
        self.osr_quiet == Some(key)
            || self.osr_disabled[Self::osr_disabled_slot(ptr, target)] == Some(key)
    }

    fn mark_osr_disabled(&mut self, ptr: usize, target: u32) {
        let slot = Self::osr_disabled_slot(ptr, target);
        self.osr_disabled[slot] = Some((ptr, target));
    }

    fn store_fast(
        &mut self,
        function: &Rc<FunctionInfo>,
        required: usize,
        arg_kinds: &[SlotKind],
        compiled: Option<Rc<CompiledJitFunction>>,
    ) {
        let Some(kinds_bits) = pack_kinds(arg_kinds) else {
            return;
        };
        let ptr = Rc::as_ptr(function) as usize;
        self.note_live(function);
        self.fast_put(FastEntry {
            ptr,
            required: required.min(u32::MAX as usize) as u32,
            kinds_bits,
            compiled,
            probed: true,
            fail_streak: 0,
        });
    }

    /// Zera a contagem de falhas após uma execução nativa completa.
    fn note_jit_success(&mut self, ptr: usize) {
        let base = Self::fast_slot(ptr);
        for way in &mut self.fast[base..base + FAST_WAYS] {
            if let Some(entry) = way {
                if entry.ptr == ptr {
                    entry.fail_streak = 0;
                    return;
                }
            }
        }
    }

    /// Conta uma falha de execução nativa; após `MAX_JIT_FALLBACK_STREAK`
    /// seguidas, tira a função do JIT.
    fn note_jit_fallback(&mut self, ptr: usize) {
        let base = Self::fast_slot(ptr);
        let mut disable = false;
        for way in &mut self.fast[base..base + FAST_WAYS] {
            if let Some(entry) = way {
                if entry.ptr == ptr {
                    entry.fail_streak += 1;
                    if u32::from(entry.fail_streak) >= MAX_JIT_FALLBACK_STREAK {
                        entry.compiled = None;
                        entry.probed = false;
                        entry.required = FAST_REJECT;
                        disable = true;
                    }
                    break;
                }
            }
        }
        if disable {
            if let Some(entry) = self.entries.get_mut(&ptr) {
                entry.disabled = true;
            }
            if let Some((cached_key, _, _, _)) = &self.last_compiled {
                if *cached_key == ptr {
                    self.last_compiled = None;
                }
            }
        }
    }

    /// Guarda só o número de argumentos lidos, sem resolver a compilação.
    fn store_fast_required(&mut self, function: &Rc<FunctionInfo>, required: usize) {
        let ptr = Rc::as_ptr(function) as usize;
        self.note_live(function);
        self.fast_put(FastEntry {
            ptr,
            required: required.min(u32::MAX as usize - 1) as u32,
            kinds_bits: 0,
            compiled: None,
            probed: false,
            fail_streak: 0,
        });
    }

    /// Marca a função como nunca elegível (flags incompatíveis).
    fn store_fast_reject(&mut self, function: &Rc<FunctionInfo>) {
        let ptr = Rc::as_ptr(function) as usize;
        self.note_live(function);
        self.fast_put(FastEntry {
            ptr,
            required: FAST_REJECT,
            kinds_bits: 0,
            compiled: None,
            probed: false,
            fail_streak: 0,
        });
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

    fn compiled_for(
        &mut self,
        function: &Rc<FunctionInfo>,
        arg_kinds: &[SlotKind],
    ) -> Option<Rc<CompiledJitFunction>> {
        let key = Rc::as_ptr(function) as usize;
        if let Some((cached_key, cached_function, cached_arg_kinds, compiled)) = &self.last_compiled
            && *cached_key == key
            && Rc::ptr_eq(cached_function, function)
            && cached_arg_kinds.as_ref() == arg_kinds
        {
            return compiled.clone();
        }
        let requested: Rc<[SlotKind]> = Rc::from(arg_kinds);
        let mut entry = match self.entries.remove(&key) {
            Some(entry) if Rc::ptr_eq(&entry.function, function) => entry,
            _ => JitEntry {
                function: function.clone(),
                variants: Vec::new(),
                generic_only: false,
                disabled: false,
            },
        };
        if entry.disabled {
            self.entries.insert(key, entry);
            self.store_fast_reject(function);
            return None;
        }
        let (compiled, variant_kinds) = if entry.generic_only {
            let variant = &entry.variants[0];
            (variant.compiled.clone(), requested)
        } else if let Some(variant) = entry
            .variants
            .iter()
            .find(|variant| variant.arg_kinds.as_ref() == arg_kinds)
        {
            (variant.compiled.clone(), requested)
        } else {
            let to_compile = if entry.variants.len() < MAX_SIGNATURE_VARIANTS {
                requested.clone()
            } else {
                entry.generic_only = true;
                entry.variants.clear();
                Rc::from(vec![SlotKind::Value; arg_kinds.len()])
            };
            let compiled = match self
                .compiler
                .compile_baseline_with_arg_kinds(function, &to_compile)
            {
                Ok(code) => {
                    self.stats.compiled += 1;
                    Some(Rc::new(code))
                }
                Err(_) => {
                    self.stats.fallbacks += 1;
                    None
                }
            };
            self.stats.compile_attempts += 1;
            entry.variants.push(JitVariant {
                arg_kinds: to_compile,
                compiled: compiled.clone(),
            });
            (compiled, requested)
        };
        if compiled.is_none() {
            // Compilação falhou para esta função: não tentar de novo a cada
            // chamada; a falha fica em cache e a função roda no interpretador.
            entry.disabled = true;
            self.entries.insert(key, entry);
            self.store_fast_reject(function);
            return None;
        }
        self.entries.insert(key, entry);
        self.last_compiled = Some((
            key,
            function.clone(),
            variant_kinds.clone(),
            compiled.clone(),
        ));
        self.store_fast(
            function,
            JitCompiler::required_arg_slots(function),
            arg_kinds,
            compiled.clone(),
        );
        compiled
    }
}

/// Host seguro do JIT para o interpretador.
struct InterpJitHost<'a> {
    interp: &'a mut Interpreter,
    error: Option<RuntimeError>,
    fn_ctx: u64,
    /// HandleScope criado sob demanda para a chamada JIT atual: enraíza os
    /// resultados de heap e é liberado por inteiro ao fim da chamada.
    result_scope: Option<atom_gc::HandleScope>,
}

impl InterpJitHost<'_> {
    #[inline]
    fn root_result(&mut self, value: Value) {
        if value.as_cell().is_none() {
            return;
        }
        if self.result_scope.is_none() {
            self.result_scope = Some(self.interp.runtime.roots.handle_scope());
        }
        if let Some(scope) = &self.result_scope {
            let _ = scope.handle(value);
        }
    }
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
        let mut inline = [Value::UNDEFINED; 8];
        let heap;
        let values: &[Value] = if args.len() <= inline.len() {
            for (slot, raw) in inline.iter_mut().zip(args.iter()) {
                *slot = Value::from_i32(*raw as i32);
            }
            &inline[..args.len()]
        } else {
            heap = args
                .iter()
                .map(|raw| Value::from_i32(*raw as i32))
                .collect::<Vec<_>>();
            &heap
        };
        match self.interp.try_call_jit_direct_raw(callee, this, values) {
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
        match self.interp.invoke_callable_from_jit(callee, this, values) {
            Ok(value) => match value.as_int32() {
                Some(number) => {
                    *out = i64::from(number);
                    Ok(())
                }
                None => {
                    *out = value.to_bits() as i64;
                    Err(JitCallFailure::DeoptAfter)
                }
            },
            Err(error) => {
                self.error = Some(error);
                Err(JitCallFailure::Abort)
            }
        }
    }

    fn call_value(
        &mut self,
        callee_bits: u64,
        this_bits: u64,
        args: &[i64],
        raw_mask: u64,
        bool_mask: u64,
        out: &mut i64,
    ) -> Result<(), JitCallFailure> {
        if args.len() > u64::BITS as usize {
            return Err(JitCallFailure::Fallback);
        }
        let valid_mask = if args.len() == u64::BITS as usize {
            u64::MAX
        } else {
            (1u64 << args.len()) - 1
        };
        if (raw_mask | bool_mask) & !valid_mask != 0 || raw_mask & bool_mask != 0 {
            return Err(JitCallFailure::Fallback);
        }
        let callee = Value::from_bits(callee_bits).map_err(|_| JitCallFailure::Fallback)?;
        let this = Value::from_bits(this_bits).map_err(|_| JitCallFailure::Fallback)?;
        let mut inline = [Value::UNDEFINED; 8];
        let heap;
        let values: &[Value] = if args.len() <= inline.len() {
            for (index, raw) in args.iter().copied().enumerate() {
                let bit = 1u64 << index;
                inline[index] = if raw_mask & bit != 0 {
                    Value::from_bits(raw as u64).map_err(|_| JitCallFailure::Fallback)?
                } else if bool_mask & bit != 0 {
                    match raw {
                        0 => Value::FALSE,
                        1 => Value::TRUE,
                        _ => return Err(JitCallFailure::Fallback),
                    }
                } else {
                    let Ok(number) = i32::try_from(raw) else {
                        return Err(JitCallFailure::Fallback);
                    };
                    Value::from_i32(number)
                };
            }
            &inline[..args.len()]
        } else {
            let mut list = Vec::with_capacity(args.len());
            for (index, raw) in args.iter().copied().enumerate() {
                let bit = 1u64 << index;
                let value = if raw_mask & bit != 0 {
                    Value::from_bits(raw as u64).map_err(|_| JitCallFailure::Fallback)?
                } else if bool_mask & bit != 0 {
                    match raw {
                        0 => Value::FALSE,
                        1 => Value::TRUE,
                        _ => return Err(JitCallFailure::Fallback),
                    }
                } else {
                    let Ok(number) = i32::try_from(raw) else {
                        return Err(JitCallFailure::Fallback);
                    };
                    Value::from_i32(number)
                };
                list.push(value);
            }
            heap = list;
            &heap
        };
        // Nested frames stay interpreted while this native caller is active.
        let jit_enabled = std::mem::replace(&mut self.interp.jit.enabled, false);
        let call_result = self.interp.invoke_callable_from_jit(callee, this, values);
        self.interp.jit.enabled = jit_enabled;
        match call_result {
            Ok(value) => {
                self.root_result(value);
                *out = value.to_bits() as i64;
                Ok(())
            }
            Err(error) => {
                self.error = Some(error);
                Err(JitCallFailure::Abort)
            }
        }
    }

    fn get_prop(
        &mut self,
        object_bits: u64,
        key_index: u32,
        feedback_slot: u32,
        out: &mut i64,
    ) -> Result<(), JitCallFailure> {
        let object = match Value::from_bits(object_bits) {
            Ok(value) => value,
            Err(_) => return Err(JitCallFailure::Fallback),
        };
        let validate = |function: &FunctionInfo| {
            matches!(
                function.constants.get(key_index as usize),
                Some(atom_bytecode::Constant::String(_))
            ) && feedback_slot < u32::from(function.feedback_count)
        };
        let fn_id = if self.fn_ctx == 0 {
            let Some(frame) = self.interp.stack.top() else {
                return Err(JitCallFailure::Abort);
            };
            let function = frame.function();
            if !validate(function) {
                return Err(JitCallFailure::Abort);
            }
            Rc::as_ptr(function) as usize as u64
        } else {
            let Some(function) = self
                .fn_ctx
                .checked_sub(1)
                .and_then(|slot| self.interp.jit.fn_ctxs.get(slot as usize))
                .map(|(function, _)| function)
            else {
                return Err(JitCallFailure::Abort);
            };
            if !validate(function) {
                return Err(JitCallFailure::Abort);
            }
            Rc::as_ptr(function) as usize as u64
        };
        let Some(shape) = atom_objects::object_shape_id(&self.interp.runtime.heap, object) else {
            self.interp.runtime.ic_table.prop_misses += 1;
            return Err(JitCallFailure::Fallback);
        };
        // O IC só contém shapes sem acessores (validado na inserção pelo
        // interpretador); o hit não precisa reconsultar a ShapeTable.
        let cached_slot =
            self.interp
                .runtime
                .ic_table
                .lookup_prop(fn_id, feedback_slot as u16, shape);
        let Some(value) = cached_slot.and_then(|slot| {
            atom_objects::object_get_slot(&self.interp.runtime.heap, object, shape, slot)
        }) else {
            self.interp.runtime.ic_table.prop_misses += 1;
            return Err(JitCallFailure::Fallback);
        };
        self.interp.runtime.ic_table.prop_hits += 1;
        self.root_result(value);
        *out = value.to_bits() as i64;
        Ok(())
    }

    fn add(
        &mut self,
        left: i64,
        left_kind: SlotKind,
        right: i64,
        right_kind: SlotKind,
        out: &mut i64,
    ) -> Result<(), JitCallFailure> {
        let decode = |raw: i64, kind| match kind {
            SlotKind::Value => Value::from_bits(raw as u64).ok(),
            SlotKind::Int32 => i32::try_from(raw).ok().map(Value::from_i32),
            SlotKind::Double => Some(Value::from_f64(f64::from_bits(raw as u64))),
            SlotKind::Bool => Some(Value::from_bool(raw != 0)),
        };
        let (Some(left), Some(right)) = (decode(left, left_kind), decode(right, right_kind)) else {
            return Err(JitCallFailure::Fallback);
        };
        let is_string = |value: Value| {
            value
                .as_cell()
                .and_then(|cell| self.interp.runtime.heap.get(cell))
                .is_some_and(|cell| matches!(cell.data(), atom_objects::HeapCell::String(_)))
        };
        if !is_string(left) || !is_string(right) {
            return Err(JitCallFailure::Fallback);
        }
        let _left_root = self.interp.runtime.roots.pin(left);
        let _right_root = self.interp.runtime.roots.pin(right);
        match self.interp.runtime.concat_strings(left, right) {
            Ok(value) => {
                self.root_result(value);
                *out = value.to_bits() as i64;
                Ok(())
            }
            Err(error) => {
                self.error = Some(error);
                Err(JitCallFailure::Abort)
            }
        }
    }

    fn set_prop(
        &mut self,
        object_bits: u64,
        raw_value: i64,
        value_kind: SlotKind,
        key_index: u32,
        feedback_slot: u32,
    ) -> Result<(), JitCallFailure> {
        let object = match Value::from_bits(object_bits) {
            Ok(value) => value,
            Err(_) => return Err(JitCallFailure::Fallback),
        };
        let value = match deopt_slot_value(raw_value, value_kind) {
            Ok(value) => value,
            Err(error) => {
                self.error = Some(error);
                return Err(JitCallFailure::Abort);
            }
        };
        let validate = |function: &FunctionInfo| {
            matches!(
                function.constants.get(key_index as usize),
                Some(atom_bytecode::Constant::String(_))
            ) && feedback_slot < u32::from(function.feedback_count)
        };
        let fn_id = if self.fn_ctx == 0 {
            let Some(frame) = self.interp.stack.top() else {
                return Err(JitCallFailure::Abort);
            };
            let function = frame.function();
            if !validate(function) {
                return Err(JitCallFailure::Abort);
            }
            Rc::as_ptr(function) as usize as u64
        } else {
            let Some(function) = self
                .fn_ctx
                .checked_sub(1)
                .and_then(|slot| self.interp.jit.fn_ctxs.get(slot as usize))
                .map(|(function, _)| function)
            else {
                return Err(JitCallFailure::Abort);
            };
            if !validate(function) {
                return Err(JitCallFailure::Abort);
            }
            Rc::as_ptr(function) as usize as u64
        };
        let Some(shape) = atom_objects::object_shape_id(&self.interp.runtime.heap, object) else {
            self.interp.runtime.ic_table.prop_misses += 1;
            return Err(JitCallFailure::Fallback);
        };
        let cached_slot =
            self.interp
                .runtime
                .ic_table
                .lookup_prop(fn_id, feedback_slot as u16, shape);
        let Some(slot) = cached_slot else {
            self.interp.runtime.ic_table.prop_misses += 1;
            return Err(JitCallFailure::Fallback);
        };
        if !atom_objects::object_set_slot(&mut self.interp.runtime.heap, object, shape, slot, value)
        {
            self.interp.runtime.ic_table.prop_misses += 1;
            return Err(JitCallFailure::Fallback);
        }
        self.interp.runtime.ic_table.prop_hits += 1;
        Ok(())
    }

    fn load_const(&mut self, fn_ctx: u64, index: u32) -> Result<u64, JitHostAbort> {
        let function = if fn_ctx == 0 {
            self.interp
                .stack
                .top()
                .map(|frame| frame.function().clone())
        } else {
            fn_ctx
                .checked_sub(1)
                .and_then(|slot| self.interp.jit.fn_ctxs.get(slot as usize))
                .map(|(function, _)| function.clone())
        }
        .ok_or(JitHostAbort)?;
        let value = match function.constants.get(index as usize) {
            Some(atom_bytecode::Constant::Number(number)) => Value::from_f64(*number),
            Some(atom_bytecode::Constant::String(units)) => {
                self.interp.runtime.intern_units(units).map_err(|error| {
                    self.error = Some(error);
                    JitHostAbort
                })?
            }
            _ => return Err(JitHostAbort),
        };
        Ok(value.to_bits())
    }

    fn to_boolean(&mut self, val_bits: u64) -> u64 {
        Value::from_bits(val_bits)
            .map(|value| {
                u64::from(crate::convert::to_boolean_value(
                    &self.interp.runtime,
                    value,
                ))
            })
            .unwrap_or(0)
    }

    fn strict_eq(&mut self, left_bits: u64, right_bits: u64) -> Result<u64, JitHostAbort> {
        let left = Value::from_bits(left_bits).map_err(|_| JitHostAbort)?;
        let right = Value::from_bits(right_bits).map_err(|_| JitHostAbort)?;
        Ok(u64::from(crate::ops::strict_equal(
            &self.interp.runtime,
            left,
            right,
        )))
    }

    fn lookup_call(&mut self, callee_bits: u64, args: &[i64]) -> Option<JitCallTarget> {
        let callee = Value::from_bits(callee_bits).ok()?;
        let values: Vec<Value> = args
            .iter()
            .map(|raw| Value::from_i32(*raw as i32))
            .collect();
        let target = self
            .interp
            .direct_target_for(callee_bits, callee, &values)?;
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

fn deopt_slot_value(raw: i64, kind: SlotKind) -> Result<Value, RuntimeError> {
    match kind {
        SlotKind::Value => Value::from_bits(raw as u64)
            .map_err(|error| RuntimeError::TypeError(format!("valor de deopt inválido: {error}"))),
        SlotKind::Int32 => i32::try_from(raw)
            .map(Value::from_i32)
            .map_err(|_| RuntimeError::TypeError("int32 inválido no deopt".to_string())),
        SlotKind::Double => Ok(Value::from_f64(f64::from_bits(raw as u64))),
        SlotKind::Bool => Ok(Value::from_bool(raw != 0)),
    }
}

impl Interpreter {
    /// Resolve `LoadName` para o JIT: lê o nome pelo escopo léxico/global.
    pub(crate) fn jit_load_name(&mut self, index: u32) -> Result<(Value, bool), RuntimeError> {
        let function = self.current_function()?;
        let fn_id = Rc::as_ptr(&function) as usize as u64;
        if let Some(value) = crate::vm_ops::cached_jit_global_value(self, fn_id, index) {
            return Ok((value, false));
        }
        let units = crate::vm_ops::constant_units_of(&function, 0, index)?;
        let start = crate::vm_ops::current_env(self)?;
        let (resolution, saw_with) = crate::vm_ops::resolve_name_from_scoped(self, start, units)?;
        match resolution {
            crate::vm_ops::NameResolution::Binding(_, snapshot) => Ok((snapshot.value, true)),
            crate::vm_ops::NameResolution::Object { object, key } => {
                let value = crate::vm_ops::get_property_value(self, object, &key)?;
                if !saw_with && object == self.runtime.global_object {
                    crate::vm_ops::cache_jit_global_resolution(
                        self, &function, index, object, &key,
                    );
                }
                Ok((value, false))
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
        let fn_id = Rc::as_ptr(function) as usize as u64;
        if let Some(value) = crate::vm_ops::cached_jit_global_value(self, fn_id, index) {
            return Ok((value, false));
        }
        let units = crate::vm_ops::constant_units_of(function, 0, index)?;
        let (resolution, saw_with) = match env.or(self.runtime.global_env) {
            Some(start) => crate::vm_ops::resolve_name_from_scoped(self, start, units)?,
            None => (crate::vm_ops::NameResolution::Unbound, false),
        };
        match resolution {
            crate::vm_ops::NameResolution::Binding(_, snapshot) => Ok((snapshot.value, true)),
            crate::vm_ops::NameResolution::Object { object, key } => {
                let value = crate::vm_ops::get_property_value(self, object, &key)?;
                if !saw_with && object == self.runtime.global_object {
                    crate::vm_ops::cache_jit_global_resolution(self, function, index, object, &key);
                }
                Ok((value, false))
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
    fn direct_target_for(
        &mut self,
        callee_bits: u64,
        function: Value,
        args: &[Value],
    ) -> Option<DirectTarget> {
        if !self.jit.enabled {
            return None;
        }
        if let Some(target) = self.jit.last_call_for(callee_bits, args) {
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
        let required = JitCompiler::required_arg_slots(&info);
        let arg_kinds: Vec<SlotKind> = (0..required)
            .map(|index| jit_arg_kind(args.get(index).copied().unwrap_or(Value::UNDEFINED)))
            .collect();
        let compiled = self.jit.compiled_for(&info, &arg_kinds)?;
        if compiled.uses_runtime
            || compiled.return_kind != SlotKind::Int32
            || compiled
                .arg_kinds
                .iter()
                .any(|kind| *kind != SlotKind::Int32)
        {
            return None;
        }
        if args.len() < compiled.arg_slots {
            return None;
        }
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
        args: &[Value],
    ) -> Result<Option<i32>, RuntimeError> {
        if !self.jit.enabled {
            return Ok(None);
        }
        let callee_bits = function.to_bits();
        let Some(target) = self.direct_target_for(callee_bits, function, args) else {
            return Ok(None);
        };
        let arg_count = target.compiled.arg_slots;
        if arg_count > args.len() {
            return Ok(None);
        }
        if args[..arg_count].iter().any(|value| !value.is_int32()) {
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
            regs[1 + reg_count + index] = i64::from(args[index].as_int32().ok_or_else(|| {
                RuntimeError::TypeError("argumento JIT int32 inválido".to_string())
            })?);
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
                    fn_ctx: target.fn_ctx,
                    result_scope: None,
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
    #[inline(always)]
    pub(crate) fn try_jit_top_frame(&mut self) -> Result<Option<Option<Value>>, RuntimeError> {
        if !self.jit.enabled {
            return Ok(None);
        }
        // Chamado só na primeira entrada de um frame de interpretador em pc 0.
        // Rejeição rápida: função já comprovadamente fora do JIT.
        if let Some(frame) = self.stack.top() {
            let fn_ptr = Rc::as_ptr(frame.function()) as usize;
            if let Some(entry) = self.jit.fast_get(fn_ptr) {
                if entry.required == FAST_REJECT
                    || (entry.probed && entry.compiled.is_none())
                {
                    return Ok(None);
                }
            }
        }
        self.try_jit_top_frame_enabled()
    }

    fn try_jit_top_frame_enabled(&mut self) -> Result<Option<Option<Value>>, RuntimeError> {
        let fn_ptr = {
            let Some(frame) = self.stack.top() else {
                return Ok(None);
            };
            if frame.pc() != 0 || frame.kind() != FrameKind::Interpreter {
                return Ok(None);
            }
            Rc::as_ptr(frame.function()) as usize
        };
        let cached_required = self.jit.fast_get(fn_ptr).map(|entry| entry.required);
        let arg_count = match cached_required {
            Some(FAST_REJECT) => return Ok(None),
            Some(required) => required as usize,
            None => {
                let function = self
                    .stack
                    .top()
                    .ok_or_else(|| RuntimeError::MissingFrame)?
                    .function()
                    .clone();
                if function.is_constructor
                    || function.is_derived_constructor
                    || function.is_generator
                    || function.is_async
                    || function.is_module
                {
                    self.jit.store_fast_reject(&function);
                    return Ok(None);
                }
                let required = JitCompiler::required_arg_slots(&function);
                self.jit.store_fast_required(&function, required);
                required
            }
        };
        let reg_count = usize::from(
            self.stack
                .top()
                .ok_or_else(|| RuntimeError::MissingFrame)?
                .function()
                .reg_count,
        );
        let mut inline_values = [Value::UNDEFINED; INLINE_JIT_ARGS];
        let mut inline_kinds = [SlotKind::Int32; INLINE_JIT_ARGS];
        let mut heap_values: Vec<Value> = Vec::new();
        let mut heap_kinds: Vec<SlotKind> = Vec::new();
        if arg_count <= INLINE_JIT_ARGS {
            for index in 0..arg_count {
                let value = self.load_argument(index as u32)?;
                inline_values[index] = value;
                inline_kinds[index] = jit_arg_kind(value);
            }
        } else {
            heap_values.reserve(arg_count);
            heap_kinds.reserve(arg_count);
            for index in 0..arg_count {
                let value = self.load_argument(index as u32)?;
                heap_values.push(value);
                heap_kinds.push(jit_arg_kind(value));
            }
        }
        let (arg_values, arg_kinds): (&[Value], &[SlotKind]) = if arg_count <= inline_values.len() {
            (&inline_values[..arg_count], &inline_kinds[..arg_count])
        } else {
            (&heap_values, &heap_kinds)
        };
        let compiled = match self.jit.fast_get(fn_ptr) {
            Some(entry) if entry.probed && kinds_fit(entry.kinds_bits, arg_kinds) => {
                entry.compiled.clone()
            }
            _ => {
                let function = self
                    .stack
                    .top()
                    .ok_or_else(|| RuntimeError::MissingFrame)?
                    .function()
                    .clone();
                self.jit.compiled_for(&function, arg_kinds)
            }
        };
        let Some(compiled) = compiled else {
            return Ok(None);
        };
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
        for (index, (value, kind)) in arg_values
            .iter()
            .copied()
            .zip(compiled.arg_kinds.iter().copied())
            .enumerate()
        {
            regs[1 + reg_count + index] = match kind {
                SlotKind::Int32 => i64::from(value.as_int32().ok_or_else(|| {
                    RuntimeError::TypeError("argumento JIT int32 inválido".to_string())
                })?),
                SlotKind::Bool => i64::from(value.as_bool().ok_or_else(|| {
                    RuntimeError::TypeError("argumento JIT booleano inválido".to_string())
                })?),
                SlotKind::Value => value.to_bits() as i64,
                SlotKind::Double => {
                    self.jit.stats.fallbacks += 1;
                    return Ok(None);
                }
            };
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
                    fn_ctx: 0,
                    result_scope: None,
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
                self.jit.note_jit_success(fn_ptr);
                let value = match compiled.return_kind {
                    SlotKind::Value => Value::from_bits(ret as u64).map_err(|error| {
                        RuntimeError::TypeError(format!("retorno JIT inválido: {error}"))
                    })?,
                    SlotKind::Int32 => Value::from_f64(ret as f64),
                    SlotKind::Double => Value::from_f64(f64::from_bits(ret as u64)),
                    SlotKind::Bool => Value::from_bool(ret != 0),
                };
                Ok(Some(self.finish_frame(value)?))
            }
            JitExecOutcome::DeoptAtPc { resume_pc } => {
                let metadata = compiled
                    .deopt_points
                    .iter()
                    .find(|point| point.resume_pc == resume_pc)
                    .cloned()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("metadados de deopt ausentes para JIT".to_string())
                    })?;
                let frame = self
                    .stack
                    .top_mut()
                    .ok_or_else(|| RuntimeError::MissingFrame)?;
                for &(slot, kind) in &metadata.stack_map.live_slots {
                    let raw = if slot == u16::MAX {
                        regs[compiled.acc_slot]
                    } else {
                        regs[1 + usize::from(slot)]
                    };
                    let value = deopt_slot_value(raw, kind)?;
                    if slot == u16::MAX {
                        frame.set_accumulator(value);
                    } else if !frame.set_register(slot, value) {
                        return Err(RuntimeError::TypeError(
                            "registrador inválido no deopt".to_string(),
                        ));
                    }
                }
                frame.set_pc(resume_pc as usize);
                frame.fault_pc = resume_pc as usize;
                self.jit.stats.fallbacks += 1;
                self.jit.note_jit_fallback(fn_ptr);
                Ok(Some(None))
            }
            JitExecOutcome::DeoptAfterCall { resume_pc } => {
                let metadata = compiled
                    .deopt_points
                    .iter()
                    .find(|point| point.resume_pc == resume_pc)
                    .cloned()
                    .ok_or_else(|| {
                        RuntimeError::TypeError(
                            "metadados de retorno/deopt ausentes para JIT".to_string(),
                        )
                    })?;
                let accumulator =
                    Value::from_bits(regs[compiled.acc_slot] as u64).map_err(|error| {
                        RuntimeError::TypeError(format!("retorno JIT inválido: {error}"))
                    })?;
                let frame = self
                    .stack
                    .top_mut()
                    .ok_or_else(|| RuntimeError::MissingFrame)?;
                for &(slot, kind) in &metadata.stack_map.live_slots {
                    if slot == u16::MAX {
                        continue;
                    }
                    let raw = regs[1 + usize::from(slot)];
                    let value = deopt_slot_value(raw, kind)?;
                    if !frame.set_register(slot, value) {
                        return Err(RuntimeError::TypeError(
                            "registrador inválido no deopt".to_string(),
                        ));
                    }
                }
                frame.set_accumulator(accumulator);
                frame.set_pc(resume_pc as usize);
                frame.fault_pc = resume_pc as usize;
                self.jit.stats.fallbacks += 1;
                self.jit.note_jit_fallback(fn_ptr);
                Ok(Some(None))
            }
            _ => {
                self.jit.stats.fallbacks += 1;
                self.jit.note_jit_fallback(fn_ptr);
                Ok(None)
            }
        }
    }

    /// Conta um salto de retorno e, ao atingir o limiar, tenta entrar no OSR
    /// para o cabeçalho `target`. O `pc` do frame já deve apontar para o alvo.
    #[inline]
    pub(crate) fn maybe_enter_osr(&mut self, target: u32) -> Result<(), RuntimeError> {
        if !self.jit.enabled {
            return Ok(());
        }
        // Laço já marcado como fora do OSR: sai sem chamar o caminho lento.
        if let Some(frame) = self.stack.top() {
            if frame.kind() == FrameKind::Interpreter && frame.pc() == target as usize {
                let ptr = Rc::as_ptr(frame.function()) as usize;
                if self.jit.osr_is_disabled(ptr, target) {
                    return Ok(());
                }
            }
        }
        self.maybe_enter_osr_enabled(target)
    }

    fn maybe_enter_osr_enabled(&mut self, target: u32) -> Result<(), RuntimeError> {
        let Some(frame) = self.stack.top() else {
            return Ok(());
        };
        if frame.kind() != FrameKind::Interpreter || frame.pc() != target as usize {
            return Ok(());
        }
        let ptr = Rc::as_ptr(frame.function()) as usize;
        let key = (ptr, target);
        if self.jit.osr_is_disabled(ptr, target) {
            return Ok(());
        }
        let function = frame.function().clone();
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
                self.jit.mark_osr_disabled(key.0, key.1);
                self.mark_frame_osr_disabled();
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
                    self.jit.mark_osr_disabled(key.0, key.1);
                    self.mark_frame_osr_disabled();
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
        self.jit.mark_osr_disabled(key.0, key.1);
        self.mark_frame_osr_disabled();
    }

    fn mark_frame_osr_disabled(&mut self) {
        if let Some(frame) = self.stack.top_mut() {
            frame.osr_disabled = true;
        }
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
            JitExecOutcome::DeoptAtPc { .. } => {
                self.jit.stats.fallbacks += 1;
                disable = true;
            }
            JitExecOutcome::DeoptAfterCall { .. } => {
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
