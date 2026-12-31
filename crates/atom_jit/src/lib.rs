//! JIT do ATOM: memória W^X, stack maps, OSR, desotimização e otimizador (OPT-05 a OPT-10).

pub mod baseline;
mod codegen;
mod emit;
mod liveness;
pub mod stackmap;
pub mod wx_memory;
mod x64;

#[cfg(test)]
mod tests;

pub use baseline::{CompiledJitFunction, JitCompiler, OptPassSummary, SpeculationPlan};
pub use stackmap::{
    DeoptMetadata, ExitValueKind, JitExecOutcome, LiveSite, OsrEntry, OsrMeta, SlotKind, StackMap,
};
pub use wx_memory::ExecutableCode;

use std::ffi::c_void;

/// Tabela de helpers de runtime passada ao código nativo que usa `LoadName`/
/// `Call` (segundo argumento Win64, `rdx`).
#[repr(C)]
pub struct JitRuntime {
    /// Ponteiro opaco do host (no interpretador, o contexto da VM).
    pub ctx: *mut c_void,
    /// Resolve um nome. Devolve os bits de `Value` em `rax`, ou `0` quando
    /// falha; `cache_entry` aponta para os dois slots persistentes do IC.
    pub resolve_name: unsafe extern "C" fn(*mut c_void, u64, u32, *mut i64) -> i64,
    /// Executa uma chamada JS. Devolve `OK`, `FALLBACK`, `DEOPT_AFTER` ou `ABORT`.
    pub call: unsafe extern "C" fn(*mut c_void, *mut JitCallRequest) -> u64,
    /// Limite inferior de `rsp` para chamadas diretas (cresce para baixo).
    pub stack_limit: usize,
    /// Tenta ler um campo próprio por feedback já aquecido.
    pub get_prop: unsafe extern "C" fn(*mut c_void, *mut JitGetPropRequest) -> u64,
    /// Executa concatenação de strings primitivas.
    pub add: unsafe extern "C" fn(*mut c_void, *mut JitAddRequest) -> u64,
    /// Tenta escrever um campo próprio por feedback já aquecido.
    pub set_prop: unsafe extern "C" fn(*mut c_void, *mut JitSetPropRequest) -> u64,
    /// Carrega uma constante não-i32 (ex.: string) devolvendo bits de `Value` (0 = abort).
    pub load_const: unsafe extern "C" fn(*mut c_void, u64, u32) -> i64,
    /// Converte bits de `Value` para booleano (0 ou 1).
    pub to_boolean: unsafe extern "C" fn(*mut c_void, u64) -> u64,
    /// Compara dois `Value` com `===` (0 ou 1).
    pub strict_eq: unsafe extern "C" fn(*mut c_void, u64, u64) -> u64,
}

/// Pedido de leitura de campo especulativa montado pelo código nativo.
#[repr(C)]
pub struct JitGetPropRequest {
    pub object: u64,
    pub key_index: u32,
    pub feedback_slot: u32,
    /// Resultado `int32` desempacotado, escrito pelo helper.
    pub out: i64,
}

/// Pedido de adição de valores com tags explícitas de representação.
#[repr(C)]
pub struct JitAddRequest {
    pub left: i64,
    pub right: i64,
    pub out: i64,
    pub left_kind: u32,
    pub right_kind: u32,
}

/// Pedido de escrita de campo especulativa montado pelo código nativo.
#[repr(C)]
pub struct JitSetPropRequest {
    pub object: u64,
    pub value: i64,
    pub key_index: u32,
    pub feedback_slot: u32,
    pub value_kind: u32,
    pub _pad: u32,
}

/// Pedido de chamada montado pelo código nativo no stack frame.
#[repr(C)]
pub struct JitCallRequest {
    pub regs: *mut i64,
    /// Deslocamento em bytes do primeiro argumento dentro de `regs`.
    pub first_arg_disp: i32,
    pub argc: u32,
    /// Bits crus de `Value` do callee e do `this`.
    pub callee: u64,
    pub this: u64,
    /// Resultado `int32` desempacotado, ou bits `Value` para deopt pós-chamada.
    pub out: i64,
    /// Bloco de cache persistente da função chamadora.
    pub data_ptr: *mut i64,
    /// Índice do ponto de chamada no bloco de cache (5 slots cada).
    pub cache_slot: u32,
    /// `1` quando o JIT espera retorno em bits `Value` sem deopt pós-chamada.
    pub want_raw_return: u32,
    /// Máscara de bits para argumentos `SlotKind::Value` (bit `i` = arg `i`).
    pub arg_raw_mask: u64,
    /// Máscara de bits para argumentos `SlotKind::Bool` (bit `i` = arg `i`).
    pub arg_bool_mask: u64,
}

/// Alvo pronto para o `call` nativo inline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JitCallTarget {
    pub entry: u64,
    pub data_ptr: u64,
    pub frame_size: u32,
    pub arg_disp: u32,
    pub fn_ctx: u64,
}

/// Resultado de `JitRuntime::call`.
pub const JIT_CALL_OK: u64 = 0;
pub const JIT_CALL_FALLBACK: u64 = 1;
pub const JIT_CALL_ABORT: u64 = 2;
/// A chamada terminou com resultado não int32; retomar no bytecode seguinte.
pub const JIT_CALL_DEOPT_AFTER: u64 = 3;

/// Valores gravados em `regs[0]` na saída do modo `Whole`.
pub const JIT_WHOLE_DEOPT: i64 = 1;
pub const JIT_WHOLE_ABORT: i64 = 2;
pub const JIT_WHOLE_DEOPT_AT_PC: i64 = 3;
pub const JIT_WHOLE_DEOPT_AFTER_CALL: i64 = 4;

/// Resolução de nome falhou; o host já guardou o erro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JitHostAbort;

/// Falha do helper de chamada do JIT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JitCallFailure {
    /// O helper não executou efeitos observáveis; pode reiniciar no interpretador.
    Fallback,
    /// A chamada terminou uma vez, mas seu resultado exige retomar no bytecode.
    DeoptAfter,
    /// Erro JS lançado; o host já guardou o erro.
    Abort,
}

/// Interface segura entre o código nativo e o runtime (interpretador).
pub trait JitHost {
    /// Resolve um nome e devolve os bits de `Value` mais se é uma ligação
    /// estável cacheável. `fn_ctx == 0` usa o frame do topo do interpretador.
    fn resolve_name(&mut self, fn_ctx: u64, index: u32) -> Result<(u64, bool), JitHostAbort>;
    /// Chama `callee` com `this` e argumentos crus (`i64`, já `int32`).
    /// `DeoptAfter` deve escrever os bits do `Value` retornado em `out` para
    /// retomar no bytecode seguinte sem repetir a chamada.
    fn call(
        &mut self,
        callee_bits: u64,
        this_bits: u64,
        args: &[i64],
        out: &mut i64,
    ) -> Result<(), JitCallFailure>;
    /// Lê um campo próprio já especializado; em miss/troca de tipo retorna fallback.
    fn get_prop(
        &mut self,
        object_bits: u64,
        key_index: u32,
        feedback_slot: u32,
        out: &mut i64,
    ) -> Result<(), JitCallFailure>;
    /// Soma valores; o helper pode retornar fallback antes de efeitos observáveis.
    fn add(
        &mut self,
        left: i64,
        left_kind: SlotKind,
        right: i64,
        right_kind: SlotKind,
        out: &mut i64,
    ) -> Result<(), JitCallFailure>;
    /// Escreve um campo próprio já especializado; em miss/troca de tipo retorna fallback.
    fn set_prop(
        &mut self,
        object_bits: u64,
        value: i64,
        value_kind: SlotKind,
        key_index: u32,
        feedback_slot: u32,
    ) -> Result<(), JitCallFailure>;
    /// Procura o alvo compilado para preencher o cache do `call` inline.
    fn lookup_call(&mut self, _callee_bits: u64, _args: &[i64]) -> Option<JitCallTarget> {
        None
    }
    /// Carrega uma constante por índice devolvendo bits de `Value`.
    fn load_const(&mut self, _fn_ctx: u64, _index: u32) -> Result<u64, JitHostAbort> {
        Err(JitHostAbort)
    }
    /// Chama `callee` com argumentos tipados por máscaras e devolve bits de `Value` em `out`.
    fn call_value(
        &mut self,
        _callee_bits: u64,
        _this_bits: u64,
        _args: &[i64],
        _raw_mask: u64,
        _bool_mask: u64,
        _out: &mut i64,
    ) -> Result<(), JitCallFailure> {
        Err(JitCallFailure::Fallback)
    }
    /// Converte bits de `Value` para booleano JS (`0` ou `1`).
    fn to_boolean(&mut self, _val_bits: u64) -> u64 {
        0
    }
    /// Compara dois `Value` com `===` (`0` ou `1`).
    fn strict_eq(&mut self, left_bits: u64, right_bits: u64) -> Result<u64, JitHostAbort> {
        Ok(u64::from(left_bits == right_bits))
    }
}

struct HostCell<'a> {
    host: &'a mut dyn JitHost,
}

/// Tabela de runtime pronta para `execute_with_runtime`, com os callbacks
/// `extern "C"` que adaptam `JitHost`.
pub struct JitHostRuntime;

impl JitHostRuntime {
    /// Executa `f` com uma tabela de runtime na pilha que empresta `host`.
    /// Nada é alocado no heap; a tabela só vale durante `f`.
    pub fn with<R>(host: &mut dyn JitHost, f: impl FnOnce(&JitRuntime) -> R) -> R {
        let mut cell = HostCell { host };
        let ctx = (&mut cell as *mut HostCell<'_>).cast::<c_void>();
        let probe = 0u8;
        let stack = (&probe as *const u8 as usize) & !0xF;
        let table = JitRuntime {
            ctx,
            resolve_name: host_resolve_name,
            call: host_call,
            stack_limit: stack.saturating_sub(512 * 1024),
            get_prop: host_get_prop,
            add: host_add,
            set_prop: host_set_prop,
            load_const: host_load_const,
            to_boolean: host_to_boolean,
            strict_eq: host_strict_eq,
        };
        f(&table)
    }
}

unsafe extern "C" fn host_set_prop(ctx: *mut c_void, request: *mut JitSetPropRequest) -> u64 {
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    let Some(req) = (unsafe { request.as_ref() }) else {
        return JIT_CALL_ABORT;
    };
    let Ok(value_kind) = SlotKind::try_from(req.value_kind) else {
        return JIT_CALL_ABORT;
    };
    match cell.host.set_prop(
        req.object,
        req.value,
        value_kind,
        req.key_index,
        req.feedback_slot,
    ) {
        Ok(()) => JIT_CALL_OK,
        Err(JitCallFailure::Fallback) => JIT_CALL_FALLBACK,
        Err(JitCallFailure::DeoptAfter) => JIT_CALL_ABORT,
        Err(JitCallFailure::Abort) => JIT_CALL_ABORT,
    }
}

unsafe extern "C" fn host_load_const(ctx: *mut c_void, fn_ctx: u64, index: u32) -> i64 {
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return 0;
    };
    match cell.host.load_const(fn_ctx, index) {
        Ok(bits) => bits as i64,
        Err(JitHostAbort) => 0,
    }
}

unsafe extern "C" fn host_to_boolean(ctx: *mut c_void, val_bits: u64) -> u64 {
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return 0;
    };
    cell.host.to_boolean(val_bits)
}

unsafe extern "C" fn host_strict_eq(ctx: *mut c_void, left_bits: u64, right_bits: u64) -> u64 {
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return 0;
    };
    cell.host.strict_eq(left_bits, right_bits).unwrap_or(0)
}

unsafe extern "C" fn host_add(ctx: *mut c_void, request: *mut JitAddRequest) -> u64 {
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    let Some(req) = (unsafe { request.as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    let Ok(left_kind) = SlotKind::try_from(req.left_kind) else {
        return JIT_CALL_ABORT;
    };
    let Ok(right_kind) = SlotKind::try_from(req.right_kind) else {
        return JIT_CALL_ABORT;
    };
    let mut out = 0i64;
    match cell
        .host
        .add(req.left, left_kind, req.right, right_kind, &mut out)
    {
        Ok(()) => {
            req.out = out;
            JIT_CALL_OK
        }
        Err(JitCallFailure::Fallback) => JIT_CALL_FALLBACK,
        Err(JitCallFailure::DeoptAfter) => JIT_CALL_ABORT,
        Err(JitCallFailure::Abort) => JIT_CALL_ABORT,
    }
}

unsafe extern "C" fn host_get_prop(ctx: *mut c_void, request: *mut JitGetPropRequest) -> u64 {
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    let Some(req) = (unsafe { request.as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    let mut out = 0i64;
    match cell
        .host
        .get_prop(req.object, req.key_index, req.feedback_slot, &mut out)
    {
        Ok(()) => {
            req.out = out;
            JIT_CALL_OK
        }
        Err(JitCallFailure::Fallback) => JIT_CALL_FALLBACK,
        Err(JitCallFailure::DeoptAfter) => JIT_CALL_ABORT,
        Err(JitCallFailure::Abort) => JIT_CALL_ABORT,
    }
}

unsafe extern "C" fn host_resolve_name(
    ctx: *mut c_void,
    fn_ctx: u64,
    index: u32,
    cache_entry: *mut i64,
) -> i64 {
    // SAFETY: `ctx` aponta para o `HostCell` vivo dentro de `JitHostRuntime`.
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return 0;
    };
    match cell.host.resolve_name(fn_ctx, index) {
        Ok((bits, cacheable)) => {
            if cacheable && !cache_entry.is_null() {
                // SAFETY: the JIT passes two writable i64 slots in its persistent data block.
                unsafe {
                    cache_entry.write(fn_ctx.wrapping_add(1) as i64);
                    cache_entry.add(1).write(bits as i64);
                }
            }
            bits as i64
        }
        Err(JitHostAbort) => 0,
    }
}

unsafe extern "C" fn host_call(ctx: *mut c_void, request: *mut JitCallRequest) -> u64 {
    // SAFETY: `ctx` aponta para o `HostCell` vivo dentro de `JitHostRuntime`.
    let Some(cell) = (unsafe { (ctx as *mut HostCell<'_>).as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    // SAFETY: `request` aponta para o pedido montado no frame nativo.
    let Some(req) = (unsafe { request.as_mut() }) else {
        return JIT_CALL_ABORT;
    };
    let regs = req.regs;
    let first_arg_disp = req.first_arg_disp as usize;
    let argc = req.argc as usize;
    // SAFETY: os argumentos estão nos slots do frame `regs`, a partir de
    // `first_arg_disp`, por `argc` posições.
    let raw_args = unsafe {
        std::slice::from_raw_parts((regs as *const u8).add(first_arg_disp) as *const i64, argc)
    };
    let mut out = 0i64;
    let call_res = if req.want_raw_return != 0 {
        cell.host.call_value(
            req.callee,
            req.this,
            raw_args,
            req.arg_raw_mask,
            req.arg_bool_mask,
            &mut out,
        )
    } else {
        cell.host.call(req.callee, req.this, raw_args, &mut out)
    };
    match call_res {
        Ok(()) => {
            req.out = out;
            if req.want_raw_return == 0
                && !req.data_ptr.is_null()
                && let Some(target) = cell.host.lookup_call(req.callee, raw_args)
            {
                let packed = u64::from(target.frame_size) | (u64::from(target.arg_disp) << 32);
                let base = unsafe { req.data_ptr.add(req.cache_slot as usize * 5) };
                // SAFETY: o bloco de cache tem 5 slots por ponto de chamada.
                unsafe {
                    base.write(req.callee as i64);
                    base.add(1).write(target.entry as i64);
                    base.add(2).write(target.data_ptr as i64);
                    base.add(3).write(packed as i64);
                    base.add(4).write(target.fn_ctx as i64);
                }
            }
            JIT_CALL_OK
        }
        Err(JitCallFailure::Fallback) => JIT_CALL_FALLBACK,
        Err(JitCallFailure::DeoptAfter) => {
            req.out = out;
            JIT_CALL_DEOPT_AFTER
        }
        Err(JitCallFailure::Abort) => JIT_CALL_ABORT,
    }
}

/// Sentinela nativa para `Value::EMPTY` (TDZ): fora da faixa `int32`.
pub const JIT_EMPTY_SENTINEL: i64 = i64::MIN;

/// Marca de status gravada em `regs[0]` quando uma região OSR sai para o interpretador.
pub(crate) const JIT_EXIT_MAGIC: u32 = 0x4A49_5400;
/// Bits baixos variáveis do status OSR (tipo do acumulador + flag de deopt).
pub(crate) const JIT_EXIT_VARIANT_MASK: u64 = 0x1F;
pub(crate) const JIT_EXIT_KIND_MASK: u32 = 0x0F;
pub(crate) const JIT_EXIT_KIND_INT: u8 = 0;
pub(crate) const JIT_EXIT_KIND_BOOL: u8 = 1;
pub(crate) const JIT_EXIT_KIND_NONE: u8 = 2;
pub(crate) const JIT_EXIT_DEOPT_BIT: u32 = 0x10;
