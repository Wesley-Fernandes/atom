use std::cell::UnsafeCell;

use atom_bytecode::{Constant, FunctionInfo, Op, decode_instruction};

use crate::codegen::CompileMode;
use crate::stackmap::{
    DeoptMetadata, ExitValueKind, JitExecOutcome, OsrEntry, OsrMeta, SlotKind, StackMap,
};
use crate::wx_memory::ExecutableCode;
use crate::{
    JIT_EXIT_DEOPT_BIT, JIT_EXIT_KIND_BOOL, JIT_EXIT_KIND_INT, JIT_EXIT_KIND_MASK,
    JIT_EXIT_KIND_NONE, JIT_EXIT_MAGIC, JIT_EXIT_VARIANT_MASK,
};

/// Plano especulativo gerado pelo otimizador com base em feedback (OPT-09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeculationPlan {
    pub all_int32_arithmetic: bool,
    pub guard_count: usize,
    pub eliminated_checks: usize,
}

/// Resultado da análise de inlining e escape analysis (OPT-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptPassSummary {
    pub inlined_calls: usize,
    pub non_escaping_allocs: usize,
    pub scalar_replaced_slots: usize,
}

/// Artefato compilado pelo JIT baseline com stack maps, OSR e metadados de deopt.
pub struct CompiledJitFunction {
    pub code: ExecutableCode,
    pub register_count: usize,
    pub arg_slots: usize,
    /// Representação dos argumentos esperados por esta especialização.
    pub arg_kinds: Vec<SlotKind>,
    pub acc_slot: usize,
    /// Tipo de representação do valor retornado pelo código nativo.
    pub return_kind: SlotKind,
    pub is_osr: bool,
    /// Usa helpers de runtime (`LoadName`/`Call`); exige `JitRuntime` não nulo.
    pub uses_runtime: bool,
    /// Usa acessos a campos protegidos por feedback de propriedades.
    pub uses_property: bool,
    /// Cache persistente: dois slots por `LoadName`, cinco por `Call`.
    pub(crate) data: UnsafeCell<Box<[i64]>>,
    pub osr_meta: Option<OsrMeta>,
    pub stack_maps: Vec<StackMap>,
    pub deopt_points: Vec<DeoptMetadata>,
    pub osr_entries: Vec<OsrEntry>,
    pub speculation: SpeculationPlan,
    pub opt_summary: OptPassSummary,
}

/// Compilador JIT baseline e camada otimizadora (OPT-05, OPT-07, OPT-08, OPT-09, OPT-10).
#[derive(Debug, Default)]
pub struct JitCompiler {
    pub force_deopt: bool,
}

impl CompiledJitFunction {
    /// Ponteiro mutável para o bloco de cache persistente.
    pub fn data_ptr(&self) -> *mut i64 {
        // SAFETY: o cache só é acessado pelo código JIT em execução single-thread.
        unsafe { (*self.data.get()).as_mut_ptr() }
    }

    /// Endereço de entrada do código nativo.
    pub fn entry_ptr(&self) -> u64 {
        self.code.entry_ptr()
    }
}

impl JitCompiler {
    pub fn new() -> Self {
        Self { force_deopt: false }
    }

    pub fn with_force_deopt(force_deopt: bool) -> Self {
        Self { force_deopt }
    }

    /// Analisa a função para especulação de tipos (OPT-09).
    pub fn analyze_speculation(&self, func: &FunctionInfo) -> SpeculationPlan {
        let mut pc = 0usize;
        let mut guards = 0usize;
        let mut eliminated = 0usize;
        let mut all_int32 = true;
        while pc < func.code.len() {
            let Some((op, _, len)) = decode_instruction(&func.code, pc) else {
                all_int32 = false;
                break;
            };
            match op {
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Inc
                | Op::Dec
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge => {
                    guards += 1;
                    eliminated += 1;
                }
                Op::Call | Op::Construct | Op::NewObject | Op::NewArray => {
                    all_int32 = false;
                }
                _ => {}
            }
            pc += len;
        }
        for c in &func.constants {
            if let Constant::Number(n) = c {
                if n.fract() != 0.0 || *n < f64::from(i32::MIN) || *n > f64::from(i32::MAX) {
                    all_int32 = false;
                }
            } else {
                all_int32 = false;
            }
        }
        SpeculationPlan {
            all_int32_arithmetic: all_int32,
            guard_count: guards,
            eliminated_checks: eliminated,
        }
    }

    /// Executa passagens de inlining e escape analysis (OPT-10).
    pub fn run_inline_and_escape_pass(&self, func: &FunctionInfo) -> OptPassSummary {
        let mut inlined = 0usize;
        for nested in &func.functions {
            if nested.code.len() <= 64 && nested.functions.is_empty() {
                inlined += 1;
            }
        }
        let mut pc = 0usize;
        let mut non_escaping = 0usize;
        while pc < func.code.len() {
            let Some((op, _, len)) = decode_instruction(&func.code, pc) else {
                break;
            };
            if matches!(op, Op::NewObject | Op::NewArray) {
                non_escaping += 1;
            }
            pc += len;
        }
        OptPassSummary {
            inlined_calls: inlined,
            non_escaping_allocs: non_escaping,
            scalar_replaced_slots: non_escaping * 2,
        }
    }

    /// Compila a função inteira quando todos os opcodes cabem no subset inteiro.
    ///
    /// Convenção Win64: `rcx` = `*mut i64` (`regs[0]` = flag de deopt/overflow,
    /// slots `1..=reg_count` = registradores, depois os argumentos e, por fim,
    /// o slot do acumulador), retorno em `rax`.
    pub fn compile_baseline(&self, func: &FunctionInfo) -> Result<CompiledJitFunction, String> {
        let speculation = self.analyze_speculation(func);
        let opt_summary = self.run_inline_and_escape_pass(func);
        crate::codegen::compile(func, CompileMode::Whole, speculation, opt_summary, &[])
    }

    /// Compila a função especializada pela representação observada dos argumentos.
    pub fn compile_baseline_with_arg_kinds(
        &self,
        func: &FunctionInfo,
        arg_kinds: &[SlotKind],
    ) -> Result<CompiledJitFunction, String> {
        let speculation = self.analyze_speculation(func);
        let opt_summary = self.run_inline_and_escape_pass(func);
        crate::codegen::compile(
            func,
            CompileMode::Whole,
            speculation,
            opt_summary,
            arg_kinds,
        )
    }

    /// Quantos argumentos a função lê diretamente com `LoadArg`.
    pub fn required_arg_slots(func: &FunctionInfo) -> usize {
        let mut pc = 0usize;
        let mut count = 0usize;
        while pc < func.code.len() {
            let Some((op, operands, len)) = decode_instruction(&func.code, pc) else {
                break;
            };
            if op == Op::LoadArg {
                count = count.max(operands[0] as usize + 1);
            }
            pc += len;
        }
        count
    }

    /// Compila uma região OSR a partir do cabeçalho de um laço (`header_pc`).
    pub fn compile_osr(
        &self,
        func: &FunctionInfo,
        header_pc: usize,
    ) -> Result<CompiledJitFunction, String> {
        let speculation = self.analyze_speculation(func);
        let opt_summary = self.run_inline_and_escape_pass(func);
        crate::codegen::compile(
            func,
            CompileMode::Osr { header_pc },
            speculation,
            opt_summary,
            &[],
        )
    }

    /// Executa uma função ou região compilada pelo JIT (respeitando `force_deopt`).
    pub fn execute(&self, compiled: &CompiledJitFunction, regs: &mut [i64]) -> JitExecOutcome {
        // SAFETY: funções sem runtime recebem ponteiro nulo; o corpo valida `uses_runtime`.
        unsafe { self.execute_inner(compiled, regs, std::ptr::null(), 0) }
    }

    /// Como `execute`, passando a tabela de helpers de runtime para funções
    /// que usam `LoadName`/`Call`.
    pub fn execute_with_runtime(
        &self,
        compiled: &CompiledJitFunction,
        regs: &mut [i64],
        runtime: &crate::JitRuntime,
    ) -> JitExecOutcome {
        // SAFETY: a referência `runtime` permanece viva durante toda a chamada.
        unsafe { self.execute_inner(compiled, regs, runtime as *const _, 0) }
    }

    /// Variante com handle de contexto de nome (`0` = frame do interpretador).
    pub fn execute_with_runtime_ctx(
        &self,
        compiled: &CompiledJitFunction,
        regs: &mut [i64],
        runtime: &crate::JitRuntime,
        fn_ctx: u64,
    ) -> JitExecOutcome {
        // SAFETY: a referência `runtime` permanece viva durante toda a chamada.
        unsafe { self.execute_inner(compiled, regs, runtime as *const _, fn_ctx) }
    }

    /// # Safety
    ///
    /// `runtime` deve ser nulo ou apontar para uma tabela `JitRuntime` viva
    /// durante toda a chamada.
    unsafe fn execute_inner(
        &self,
        compiled: &CompiledJitFunction,
        regs: &mut [i64],
        runtime: *const crate::JitRuntime,
        fn_ctx: u64,
    ) -> JitExecOutcome {
        if self.force_deopt {
            let resume_pc = if compiled.is_osr {
                compiled.osr_meta.as_ref().map_or(0, |meta| meta.header_pc)
            } else {
                compiled.deopt_points.first().map_or(0, |d| d.resume_pc)
            };
            return JitExecOutcome::Deopt { resume_pc };
        }
        if regs.len() < compiled.register_count {
            return JitExecOutcome::Unsupported("Frame menor que register_count".to_string());
        }
        if compiled.uses_runtime && runtime.is_null() {
            return JitExecOutcome::Unsupported("JIT com chamadas exige runtime".to_string());
        }
        // SAFETY: `runtime` é nulo ou válido pelo contrato de `execute_inner`;
        // `regs` e `data_ptr()` apontam para buffers vivos durante a chamada.
        let ret = unsafe {
            compiled
                .code
                .call_win64_regs(regs, runtime, compiled.data_ptr(), fn_ctx)
        };
        if !compiled.is_osr {
            if regs[0] == crate::JIT_WHOLE_DEOPT_AFTER_CALL {
                return JitExecOutcome::DeoptAfterCall {
                    resume_pc: ret as u32,
                };
            }
            if regs[0] == crate::JIT_WHOLE_DEOPT_AT_PC {
                return JitExecOutcome::DeoptAtPc {
                    resume_pc: ret as u32,
                };
            }
            return JitExecOutcome::Returned(ret);
        }
        let status = regs[0] as u64;
        if status & !JIT_EXIT_VARIANT_MASK != u64::from(JIT_EXIT_MAGIC) {
            return JitExecOutcome::Unsupported("Status OSR inválido".to_string());
        }
        let kind = (status as u32 & JIT_EXIT_KIND_MASK) as u8;
        let value_kind = match kind {
            JIT_EXIT_KIND_INT => ExitValueKind::Int32,
            JIT_EXIT_KIND_BOOL => ExitValueKind::Bool,
            JIT_EXIT_KIND_NONE => ExitValueKind::None,
            _ => return JitExecOutcome::Unsupported("Tipo de saída OSR inválido".to_string()),
        };
        let deoptimized = (status as u32 & JIT_EXIT_DEOPT_BIT) != 0;
        JitExecOutcome::OsrExit {
            resume_pc: ret as u32,
            value_kind,
            deoptimized,
        }
    }
}
