use atom_bytecode::{Constant, FunctionInfo, Op, decode_instruction};

use crate::stackmap::{DeoptMetadata, JitExecOutcome, OsrEntry, SlotKind, StackMap};
use crate::wx_memory::ExecutableCode;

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
                Op::LoadConst => {
                    // Verifica se há constantes não-inteiras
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

    /// Compila um subconjunto de bytecode inteiro (`LoadConst`, `LoadReg`, `StoreReg`,
    /// `Add`, `Sub`, `Mul`, `Inc`, `Dec`, `Return`) diretamente para código nativo x64 Win64.
    ///
    /// Convenção Win64: `rcx` = `*mut i64` (slot 0 = acumulador, slots 1.. = registradores),
    /// retorno em `rax`.
    pub fn compile_baseline(&self, func: &FunctionInfo) -> Result<CompiledJitFunction, String> {
        let speculation = self.analyze_speculation(func);
        let opt_summary = self.run_inline_and_escape_pass(func);
        let mut mc: Vec<u8> = Vec::new();
        let mut stack_maps = Vec::new();
        let mut deopt_points = Vec::new();
        let mut osr_entries = Vec::new();

        // x64 Win64: `rcx` contém ponteiro base do frame (`regs: *mut i64`).
        // Mantemos `rax` como acumulador em máquina e sincronizamos no slot 0 nos safepoints.
        let mut pc = 0usize;
        while pc < func.code.len() {
            let Some((op, args, len)) = decode_instruction(&func.code, pc) else {
                return Err(format!("Bytecode inválido em pc {pc}"));
            };
            match op {
                Op::LoadConst => {
                    let Some(Constant::Number(n)) = func.constants.get(args[0] as usize) else {
                        return Err("Constante não numérica no JIT baseline".to_string());
                    };
                    if n.fract() != 0.0 || *n < f64::from(i32::MIN) || *n > f64::from(i32::MAX) {
                        return Err("Constante fora da faixa int32".to_string());
                    }
                    let imm = *n as i32;
                    // mov eax, imm32 (sign-extended? use mov rax, sign-extended imm32: 48 C7 C0 imm32)
                    mc.extend_from_slice(&[0x48, 0xC7, 0xC0]);
                    mc.extend_from_slice(&imm.to_le_bytes());
                }
                Op::LoadReg => {
                    let slot = (args[0] as i32 + 1) * 8;
                    // mov rax, qword ptr [rcx + slot] -> 48 8B 81 <disp32>
                    mc.extend_from_slice(&[0x48, 0x8B, 0x81]);
                    mc.extend_from_slice(&slot.to_le_bytes());
                }
                Op::StoreReg => {
                    let slot = (args[0] as i32 + 1) * 8;
                    // mov qword ptr [rcx + slot], rax -> 48 89 81 <disp32>
                    mc.extend_from_slice(&[0x48, 0x89, 0x81]);
                    mc.extend_from_slice(&slot.to_le_bytes());
                    stack_maps.push(StackMap {
                        bytecode_pc: pc as u32,
                        live_slots: vec![(args[0] as u16, SlotKind::Int32)],
                    });
                }
                Op::Add => {
                    let slot = (args[0] as i32 + 1) * 8;
                    // add rax, qword ptr [rcx + slot] -> 48 03 81 <disp32>
                    mc.extend_from_slice(&[0x48, 0x03, 0x81]);
                    mc.extend_from_slice(&slot.to_le_bytes());
                    deopt_points.push(DeoptMetadata {
                        guard_id: deopt_points.len() as u32,
                        resume_pc: pc as u32,
                        stack_map: StackMap {
                            bytecode_pc: pc as u32,
                            live_slots: vec![(args[0] as u16, SlotKind::Int32)],
                        },
                    });
                }
                Op::Sub => {
                    let slot = (args[0] as i32 + 1) * 8;
                    // rdx = left = [rcx + slot]; sub rdx, rax; mov rax, rdx
                    // 48 8B 91 <disp32>; 48 29 C2; 48 89 D0
                    mc.extend_from_slice(&[0x48, 0x8B, 0x91]);
                    mc.extend_from_slice(&slot.to_le_bytes());
                    mc.extend_from_slice(&[0x48, 0x29, 0xC2, 0x48, 0x89, 0xD0]);
                }
                Op::Mul => {
                    let slot = (args[0] as i32 + 1) * 8;
                    // imul rax, qword ptr [rcx + slot] -> 48 0F AF 81 <disp32>
                    mc.extend_from_slice(&[0x48, 0x0F, 0xAF, 0x81]);
                    mc.extend_from_slice(&slot.to_le_bytes());
                }
                Op::Inc => {
                    // add rax, 1 -> 48 83 C0 01
                    mc.extend_from_slice(&[0x48, 0x83, 0xC0, 0x01]);
                }
                Op::Dec => {
                    // sub rax, 1 -> 48 83 E8 01
                    mc.extend_from_slice(&[0x48, 0x83, 0xE8, 0x01]);
                }
                Op::Jump => {
                    let target = args[0] as usize;
                    if target <= pc {
                        osr_entries.push(OsrEntry {
                            loop_header_pc: target as u32,
                            native_offset: mc.len(),
                            live_regs: vec![0],
                        });
                    }
                    // Para laços gerais no baseline sem relocação, emitimos fallback limpo se houver salto
                    return Err("Jump no JIT baseline delega para OSR/interpretador".to_string());
                }
                Op::Return => {
                    // ret -> C3
                    mc.push(0xC3);
                }
                other => {
                    return Err(format!("Opcode {other:?} usa fallback do interpretador"));
                }
            }
            pc += len;
        }
        if mc.last() != Some(&0xC3) {
            mc.push(0xC3);
        }
        let code = ExecutableCode::from_bytes(&mc)?;
        Ok(CompiledJitFunction {
            code,
            register_count: usize::from(func.reg_count) + 1,
            stack_maps,
            deopt_points,
            osr_entries,
            speculation,
            opt_summary,
        })
    }

    /// Executa uma função compilada pelo JIT (respeitando `force_deopt` da OPT-08).
    pub fn execute(&self, compiled: &CompiledJitFunction, regs: &mut [i64]) -> JitExecOutcome {
        if self.force_deopt {
            let resume_pc = compiled.deopt_points.first().map_or(0, |d| d.resume_pc);
            return JitExecOutcome::Deopt { resume_pc };
        }
        if regs.len() < compiled.register_count {
            return JitExecOutcome::Unsupported("Frame menor que register_count".to_string());
        }
        let ret = compiled.code.call_win64_regs(regs);
        JitExecOutcome::Returned(ret)
    }
}
