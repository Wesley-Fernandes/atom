//! Análise e driver de geração do subset inteiro do JIT baseline e do OSR.

use std::collections::{BTreeSet, HashMap, VecDeque};

use atom_bytecode::{Constant, FunctionInfo, Op};

use crate::baseline::{OptPassSummary, SpeculationPlan};
use crate::liveness::{Instruction, Liveness};
use crate::stackmap::{DeoptMetadata, SlotKind, StackMap};
use crate::x64::Emitter;
use crate::{
    JIT_EXIT_DEOPT_BIT, JIT_EXIT_KIND_BOOL, JIT_EXIT_KIND_INT, JIT_EXIT_KIND_NONE, JIT_EXIT_MAGIC,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccKind {
    Bottom,
    Int,
    Bool,
    /// Bits crus de `Value` (função, `this`, `undefined`), só no modo `Whole`.
    Raw,
    Unknown,
}

impl AccKind {
    pub(crate) fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Bottom, value) | (value, Self::Bottom) => value,
            (Self::Int, Self::Int) => Self::Int,
            (Self::Bool, Self::Bool) => Self::Bool,
            (Self::Raw, Self::Raw) => Self::Raw,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompileMode {
    Whole,
    Osr { header_pc: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeoptRestore {
    None,
    R8,
    R9,
}

#[derive(Debug)]
pub(crate) enum DeoptKey {
    Whole,
    WholeAt {
        pc: u32,
    },
    Osr {
        pc: u32,
        restore: DeoptRestore,
        kind: u8,
    },
}

pub(crate) struct DeoptPatch {
    pub(crate) patch: usize,
    pub(crate) key: DeoptKey,
}

pub(crate) enum FixTarget {
    Pc(usize),
    Exit { pc: usize, kind: u8 },
}

pub(crate) struct JumpFixup {
    pub(crate) patch: usize,
    pub(crate) target: FixTarget,
}

pub(crate) struct Codegen<'a> {
    pub(crate) func: &'a FunctionInfo,
    pub(crate) liveness: &'a Liveness,
    pub(crate) mode: CompileMode,
    pub(crate) reachable: Vec<usize>,
    pub(crate) acc_in: Vec<AccKind>,
    pub(crate) reg_in: Vec<Vec<AccKind>>,
    pub(crate) reg_count: usize,
    pub(crate) max_arg: usize,
    pub(crate) arg_kinds: Vec<SlotKind>,
    pub(crate) acc_slot: usize,
    pub(crate) uses_runtime: bool,
    pub(crate) uses_property: bool,
    pub(crate) fn_ctx_slot: Option<usize>,
    pub(crate) data_slot: Option<usize>,
    pub(crate) call_slots: HashMap<usize, usize>,
    pub(crate) name_slots: HashMap<usize, usize>,
    pub(crate) slot_count: usize,
    pub(crate) entry_regs: Vec<u16>,
    pub(crate) written_regs: BTreeSet<u16>,
    pub(crate) em: Emitter,
    pub(crate) offsets: HashMap<usize, usize>,
    pub(crate) stack_maps: Vec<StackMap>,
    pub(crate) deopt_points: Vec<DeoptMetadata>,
    pub(crate) deopt_patches: Vec<DeoptPatch>,
    pub(crate) jump_fixups: Vec<JumpFixup>,
    pub(crate) abort_patches: Vec<usize>,
}

pub(crate) fn fits_i32(value: f64) -> Option<i32> {
    if value.fract() != 0.0 || value < f64::from(i32::MIN) || value > f64::from(i32::MAX) {
        return None;
    }
    Some(value as i32)
}

pub(crate) fn const_i32(func: &FunctionInfo, instruction: &Instruction) -> Option<i32> {
    match func.constants.get(instruction.args[0] as usize)? {
        Constant::Number(number) => fits_i32(*number),
        _ => None,
    }
}

pub(crate) fn static_supported(
    func: &FunctionInfo,
    instruction: &Instruction,
    mode: CompileMode,
) -> bool {
    use Op::*;
    match instruction.op {
        LoadConst => {
            const_i32(func, instruction).is_some()
                || matches!(
                    func.constants.get(instruction.args[0] as usize),
                    Some(Constant::String(_) | Constant::Number(_))
                )
        }
        LoadReg | LoadRegTdz | StoreReg | LoadTdz | LoadTrue | LoadFalse | Add | Sub | Mul
        | Div | Mod | BitOr | BitXor | BitAnd | Shl | Shr | Ushr | Eq | Ne | StrictEq
        | StrictNe | Lt | Le | Gt | Ge | Neg | Pos | Not | BitNot | Inc | Dec | ToNumber | Jump
        | JumpIfFalse | JumpIfTrue => true,
        GetProp | SetProp => matches!(mode, CompileMode::Whole),
        LoadArg | Return | LoadUndefined | LoadName | Call => matches!(mode, CompileMode::Whole),
        _ => false,
    }
}

fn successors(instruction: &Instruction, code_len: usize) -> Vec<usize> {
    match instruction.op {
        Op::Jump => vec![instruction.args[0] as usize],
        Op::JumpIfFalse | Op::JumpIfTrue => {
            let mut out = vec![instruction.args[0] as usize];
            if instruction.next_pc < code_len {
                out.push(instruction.next_pc);
            }
            out
        }
        Op::Return | Op::Throw => Vec::new(),
        _ => {
            if instruction.next_pc < code_len {
                vec![instruction.next_pc]
            } else {
                Vec::new()
            }
        }
    }
}

pub(crate) fn acc_out_kind(instruction: &Instruction, acc_in: AccKind) -> AccKind {
    acc_out_kind_regs(instruction, acc_in, &[])
}

/// Tipo do acumulador após a instrução, considerando os tipos dos registradores.
pub(crate) fn acc_out_kind_regs(
    instruction: &Instruction,
    acc_in: AccKind,
    regs: &[AccKind],
) -> AccKind {
    use Op::*;
    match instruction.op {
        LoadConst | LoadRegTdz | LoadArg => AccKind::Int,
        LoadReg => {
            let reg = instruction.args[0] as usize;
            match regs.get(reg).copied().unwrap_or(AccKind::Bottom) {
                AccKind::Bottom | AccKind::Int => AccKind::Int,
                AccKind::Bool => AccKind::Bool,
                AccKind::Raw => AccKind::Raw,
                AccKind::Unknown => AccKind::Unknown,
            }
        }
        LoadUndefined | LoadName => AccKind::Raw,
        Call => {
            let first_arg = instruction.args[2] as usize;
            let argc = instruction.args[3] as usize;
            if argc == 0
                || (first_arg..first_arg + argc)
                    .any(|reg| regs.get(reg).copied().unwrap_or(AccKind::Bottom) != AccKind::Int)
            {
                AccKind::Raw
            } else {
                AccKind::Int
            }
        }
        GetProp => AccKind::Raw,
        LoadTrue | LoadFalse => AccKind::Bool,
        StoreReg | LoadTdz | Jump | JumpIfFalse | JumpIfTrue | Return | SetProp => acc_in,
        Add => {
            let reg = instruction.args[0] as usize;
            match (acc_in, regs.get(reg).copied().unwrap_or(AccKind::Bottom)) {
                (AccKind::Int, AccKind::Bottom | AccKind::Int) => AccKind::Int,
                (AccKind::Raw, AccKind::Raw) => AccKind::Raw,
                _ => AccKind::Unknown,
            }
        }
        Sub | Mul | Div | Mod | BitOr | BitXor | BitAnd | Shl | Shr | Ushr | Inc | Dec | Neg
        | BitNot => {
            if acc_in == AccKind::Int {
                AccKind::Int
            } else {
                AccKind::Unknown
            }
        }
        StrictEq | StrictNe
            if acc_in == AccKind::Raw
                && regs.get(instruction.args[0] as usize) == Some(&AccKind::Raw) =>
        {
            AccKind::Bool
        }
        Eq | Ne | StrictEq | StrictNe | Lt | Le | Gt | Ge => {
            if matches!(acc_in, AccKind::Int | AccKind::Bool)
                && matches!(
                    regs.get(instruction.args[0] as usize).copied(),
                    Some(AccKind::Int | AccKind::Bool)
                )
            {
                AccKind::Bool
            } else {
                AccKind::Unknown
            }
        }
        ToNumber | Pos => match acc_in {
            AccKind::Int | AccKind::Bool => AccKind::Int,
            _ => AccKind::Unknown,
        },
        Not => match acc_in {
            AccKind::Int | AccKind::Bool | AccKind::Raw => AccKind::Bool,
            _ => AccKind::Unknown,
        },
        _ => AccKind::Unknown,
    }
}

pub(crate) fn exit_kind(kind: AccKind, acc_live: bool) -> Result<u8, String> {
    if !acc_live {
        return Ok(JIT_EXIT_KIND_NONE);
    }
    match kind {
        AccKind::Int => Ok(JIT_EXIT_KIND_INT),
        AccKind::Bool => Ok(JIT_EXIT_KIND_BOOL),
        _ => Err("acumulador vivo com tipo desconhecido na saída OSR".to_string()),
    }
}

pub(crate) fn emit_exit_stub(
    em: &mut Emitter,
    resume_pc: u32,
    kind: u8,
    acc_disp: i32,
    deopt: bool,
) {
    em.mov_mem_rax(acc_disp);
    let mut status = JIT_EXIT_MAGIC as i32 | i32::from(kind & 0x0F);
    if deopt {
        status |= JIT_EXIT_DEOPT_BIT as i32;
    }
    em.mov_mem0_imm32(status);
    em.mov_eax_imm32(resume_pc);
    em.ret();
}

pub(crate) fn compile(
    func: &FunctionInfo,
    mode: CompileMode,
    speculation: SpeculationPlan,
    opt_summary: OptPassSummary,
    input_arg_kinds: &[SlotKind],
) -> Result<crate::CompiledJitFunction, String> {
    let liveness = Liveness::analyze(func).ok_or_else(|| "Bytecode inválido no JIT".to_string())?;
    let start_pc = match mode {
        CompileMode::Whole => 0,
        CompileMode::Osr { header_pc } => header_pc,
    };
    let start_index = liveness
        .index_of(start_pc)
        .ok_or_else(|| format!("pc inicial {start_pc} inválido no JIT"))?;
    if matches!(mode, CompileMode::Whole) {
        if liveness.instructions.last().map(|ins| ins.op) != Some(Op::Return) {
            return Err("Função sem Return final usa fallback do interpretador".to_string());
        }
        let (live_in, acc_live) = liveness
            .live_before(start_pc)
            .ok_or_else(|| "pc inicial sem vivência".to_string())?;
        if !live_in.is_empty() || acc_live {
            return Err("Função lê registrador/acumulador antes de inicializar".to_string());
        }
    } else if !static_supported(func, &liveness.instructions[start_index], mode) {
        return Err("Cabeçalho OSR não suportado pelo JIT".to_string());
    }
    let reg_count = usize::from(func.reg_count);
    let code_len = func.code.len();

    // Conjunto alcançável a partir do ponto de entrada (laço ou função).
    let mut reachable_set = BTreeSet::new();
    let mut queue = VecDeque::new();
    reachable_set.insert(start_index);
    queue.push_back(start_index);
    let mut has_native_backedge = false;
    while let Some(index) = queue.pop_front() {
        let instruction = liveness.instructions[index];
        if !static_supported(func, &instruction, mode) {
            if matches!(mode, CompileMode::Whole) {
                return Err(format!(
                    "Opcode {:?} usa fallback do interpretador",
                    instruction.op
                ));
            }
            continue;
        }
        for target_pc in successors(&instruction, code_len) {
            if let CompileMode::Osr { header_pc } = mode {
                if target_pc == header_pc {
                    has_native_backedge = true;
                }
                if target_pc < header_pc {
                    if liveness.index_of(target_pc).is_none() {
                        return Err(format!("salto para pc inválido {target_pc}"));
                    }
                    continue;
                }
            }
            let target_index = liveness
                .index_of(target_pc)
                .ok_or_else(|| format!("salto para pc inválido {target_pc}"))?;
            if reachable_set.insert(target_index) {
                queue.push_back(target_index);
            }
        }
    }
    if matches!(mode, CompileMode::Osr { .. }) && !has_native_backedge {
        return Err("Região OSR não contém salto de retorno ao cabeçalho".to_string());
    }
    let reachable: Vec<usize> = reachable_set.iter().copied().collect();

    let mut max_arg = 0usize;
    for &index in &reachable {
        let instruction = liveness.instructions[index];
        if instruction.op == Op::LoadArg {
            max_arg = max_arg.max(instruction.args[0] as usize + 1);
        }
    }
    let acc_slot = 1 + reg_count + max_arg;
    let arg_kinds: Vec<SlotKind> = (0..max_arg)
        .map(|index| {
            input_arg_kinds
                .get(index)
                .copied()
                .unwrap_or(SlotKind::Int32)
        })
        .collect();

    let (entry_live, entry_acc_live) = liveness
        .live_before(start_pc)
        .ok_or_else(|| "pc inicial sem vivência".to_string())?;
    let entry_live_set: BTreeSet<u16> = entry_live.iter().copied().collect();
    let mut entry_regs = BTreeSet::new();
    if matches!(mode, CompileMode::Osr { .. }) {
        for &index in &reachable {
            let instruction = liveness.instructions[index];
            if !static_supported(func, &instruction, mode) {
                continue;
            }
            if instruction.op == Op::StoreReg {
                let reg = instruction.args[0];
                if (reg as usize) < reg_count && entry_live_set.contains(&(reg as u16)) {
                    entry_regs.insert(reg as u16);
                }
            }
            let uses = liveness.uses(index);
            for (reg, &used) in uses.iter().take(reg_count).enumerate() {
                if used && entry_live_set.contains(&(reg as u16)) {
                    entry_regs.insert(reg as u16);
                }
            }
        }
    }

    // Propagação de tipo do acumulador e dos registradores (Int/Bool/Raw)
    // dentro da região.
    let mut acc_in: Vec<AccKind> = vec![AccKind::Bottom; liveness.instructions.len()];
    let mut reg_in: Vec<Vec<AccKind>> =
        vec![vec![AccKind::Bottom; reg_count]; liveness.instructions.len()];
    acc_in[start_index] = if entry_acc_live {
        AccKind::Int
    } else {
        AccKind::Bottom
    };
    if matches!(mode, CompileMode::Osr { .. }) {
        for &reg in &entry_live_set {
            if (reg as usize) < reg_count {
                reg_in[start_index][reg as usize] = AccKind::Int;
            }
        }
    }
    let mut work = VecDeque::new();
    let mut in_work = vec![false; liveness.instructions.len()];
    work.push_back(start_index);
    in_work[start_index] = true;
    while let Some(index) = work.pop_front() {
        in_work[index] = false;
        let instruction = liveness.instructions[index];
        if !static_supported(func, &instruction, mode) {
            continue;
        }
        let current = acc_in[index];
        let regs_cur = reg_in[index].clone();
        let out = match instruction.op {
            Op::LoadArg => match arg_kinds
                .get(instruction.args[0] as usize)
                .copied()
                .unwrap_or(SlotKind::Int32)
            {
                SlotKind::Value => AccKind::Raw,
                SlotKind::Bool => AccKind::Bool,
                SlotKind::Int32 | SlotKind::Double => AccKind::Int,
            },
            Op::LoadConst if const_i32(func, &instruction).is_none() => AccKind::Raw,
            _ => acc_out_kind_regs(&instruction, current, &regs_cur),
        };
        let mut regs_out = regs_cur;
        match instruction.op {
            Op::StoreReg => {
                let reg = instruction.args[0] as usize;
                if reg < reg_count {
                    regs_out[reg] = current;
                }
            }
            Op::LoadTdz => {
                let reg = instruction.args[0] as usize;
                if reg < reg_count {
                    regs_out[reg] = AccKind::Int;
                }
            }
            _ => {}
        }
        for target_pc in successors(&instruction, code_len) {
            if let CompileMode::Osr { header_pc } = mode
                && target_pc < header_pc
            {
                continue;
            }
            let Some(target_index) = liveness.index_of(target_pc) else {
                continue;
            };
            if !reachable_set.contains(&target_index) {
                continue;
            }
            let mut changed = false;
            let joined = acc_in[target_index].join(out);
            if joined != acc_in[target_index] {
                acc_in[target_index] = joined;
                changed = true;
            }
            for (reg, kind) in regs_out.iter().enumerate() {
                let joined = reg_in[target_index][reg].join(*kind);
                if joined != reg_in[target_index][reg] {
                    reg_in[target_index][reg] = joined;
                    changed = true;
                }
            }
            if changed && !in_work[target_index] {
                in_work[target_index] = true;
                work.push_back(target_index);
            }
        }
    }

    let uses_runtime = matches!(mode, CompileMode::Whole)
        && reachable.iter().any(|&index| {
            let instruction = liveness.instructions[index];
            matches!(
                instruction.op,
                Op::LoadUndefined | Op::LoadName | Op::Call | Op::GetProp | Op::SetProp
            ) || (instruction.op == Op::Add
                && acc_in[index] == AccKind::Raw
                && reg_in[index]
                    .get(instruction.args[0] as usize)
                    .is_some_and(|kind| *kind == AccKind::Raw))
                || (instruction.op == Op::LoadConst && const_i32(func, &instruction).is_none())
                || (matches!(instruction.op, Op::JumpIfFalse | Op::JumpIfTrue | Op::Not)
                    && acc_in[index] == AccKind::Raw)
                || (matches!(instruction.op, Op::StrictEq | Op::StrictNe)
                    && acc_in[index] == AccKind::Raw
                    && reg_in[index]
                        .get(instruction.args[0] as usize)
                        .is_some_and(|kind| *kind == AccKind::Raw))
        });
    let uses_property = matches!(mode, CompileMode::Whole)
        && reachable
            .iter()
            .any(|&index| matches!(liveness.instructions[index].op, Op::GetProp | Op::SetProp));
    let mut next_slot = acc_slot + 1;
    let mut fn_ctx_slot = None;
    if uses_runtime {
        next_slot += 1; // runtime_slot = acc_slot + 1
        fn_ctx_slot = Some(next_slot);
        next_slot += 1;
    }
    let mut call_slots = HashMap::new();
    let mut name_slots = HashMap::new();
    if matches!(mode, CompileMode::Whole) {
        let mut call_index = 0usize;
        let mut name_index = 0usize;
        for &index in &reachable {
            match liveness.instructions[index].op {
                Op::Call => {
                    call_slots.insert(index, call_index);
                    call_index += 1;
                }
                Op::LoadName => {
                    name_slots.insert(index, name_index);
                    name_index += 1;
                }
                _ => {}
            }
        }
    }
    let data_slot = if call_slots.is_empty() && name_slots.is_empty() {
        None
    } else {
        let slot = next_slot;
        next_slot += 1;
        Some(slot)
    };
    let slot_count = next_slot;

    let codegen = Codegen {
        func,
        liveness: &liveness,
        mode,
        reachable,
        acc_in,
        reg_in,
        reg_count,
        max_arg,
        arg_kinds,
        acc_slot,
        uses_runtime,
        uses_property,
        fn_ctx_slot,
        data_slot,
        call_slots,
        name_slots,
        slot_count,
        entry_regs: entry_regs.into_iter().collect(),
        written_regs: BTreeSet::new(),
        em: Emitter::new(),
        offsets: HashMap::new(),
        stack_maps: Vec::new(),
        deopt_points: Vec::new(),
        deopt_patches: Vec::new(),
        jump_fixups: Vec::new(),
        abort_patches: Vec::new(),
    };
    crate::emit::emit_region(codegen, speculation, opt_summary)
}
