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
    DeoptMetadata, ExitValueKind, JitExecOutcome, LiveSite, OsrEntry, OsrMeta, SlotKind,
    StackMap,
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
    /// Executa uma chamada JS. Devolve `JIT_CALL_OK`/`FALLBACK`/`ABORT`.
    pub call: unsafe extern "C" fn(*mut c_void, *mut JitCallRequest) -> u64,
    /// Limite inferior de `rsp` para chamadas diretas (cresce para baixo).
    pub stack_limit: usize,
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
    /// Resultado `int32` desempacotado (escrito pelo helper).
    pub out: i64,
    /// Bloco de cache persistente da função chamadora.
    pub data_ptr: *mut i64,
    /// Índice do ponto de chamada no bloco de cache (5 slots cada).
    pub cache_slot: u32,
    pub _pad: u32,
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

/// Valores gravados em `regs[0]` na saída do modo `Whole`.
pub const JIT_WHOLE_DEOPT: i64 = 1;
pub const JIT_WHOLE_ABORT: i64 = 2;

/// Resolução de nome falhou; o host já guardou o erro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JitHostAbort;

/// Falha do helper de chamada do JIT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JitCallFailure {
    /// Resultado não é `int32`: o frame volta ao interpretador.
    Fallback,
    /// Erro JS lançado; o host já guardou o erro.
    Abort,
}

/// Interface segura entre o código nativo e o runtime (interpretador).
pub trait JitHost {
    /// Resolve um nome e devolve os bits de `Value` mais se é uma ligação
    /// estável cacheável. `fn_ctx == 0` usa o frame do topo do interpretador.
    fn resolve_name(&mut self, fn_ctx: u64, index: u32) -> Result<(u64, bool), JitHostAbort>;
    /// Chama `callee` com `this` e argumentos crus (`i64`, já `int32`);
    /// grava o resultado em `out`. `args` é um empréstimo direto dos slots
    /// do frame nativo, sem conversão.
    fn call(
        &mut self,
        callee_bits: u64,
        this_bits: u64,
        args: &[i64],
        out: &mut i64,
    ) -> Result<(), JitCallFailure>;
    /// Procura o alvo compilado para preencher o cache do `call` inline.
    fn lookup_call(&mut self, _callee_bits: u64) -> Option<JitCallTarget> {
        None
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
    pub fn with<R>(host: &mut dyn JitHost, f: impl FnOnce(*const JitRuntime) -> R) -> R {
        let mut cell = HostCell { host };
        let ctx = (&mut cell as *mut HostCell<'_>).cast::<c_void>();
        let probe = 0u8;
        let stack = (&probe as *const u8 as usize) & !0xF;
        let table = JitRuntime {
            ctx,
            resolve_name: host_resolve_name,
            call: host_call,
            stack_limit: stack.saturating_sub(512 * 1024),
        };
        f(&table)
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
    match cell.host.call(req.callee, req.this, raw_args, &mut out) {
        Ok(()) => {
            req.out = out;
            if !req.data_ptr.is_null()
                && let Some(target) = cell.host.lookup_call(req.callee)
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
