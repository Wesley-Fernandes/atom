//! Decodificação e vivência de registradores/acumulador para o JIT.
//!
//! O conjunto de bits tem um bit por registrador local e um bit extra para o
//! acumulador. Usos são superaproximados e deleções só são marcadas quando o
//! opcode realmente escreve o destino, para que a vivência seja conservadora.

use std::collections::HashMap;

use atom_bytecode::{FunctionInfo, Op, OperandKind, decode_instruction, operands};

/// Instrução decodificada do bytecode.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Instruction {
    pub(crate) pc: usize,
    pub(crate) op: Op,
    pub(crate) args: [u32; 5],
    #[allow(dead_code)]
    pub(crate) len: usize,
    pub(crate) next_pc: usize,
}

/// Vivência calculada para cada instrução da função.
pub(crate) struct Liveness {
    pub(crate) instructions: Vec<Instruction>,
    pub(crate) index_by_pc: HashMap<usize, usize>,
    /// Índices de registradores vivos antes de cada instrução.
    pub(crate) live_in: Vec<Vec<u16>>,
    /// `true` se o acumulador está vivo antes da instrução.
    pub(crate) acc_live_in: Vec<bool>,
    /// Bits de uso (registradores + acumulador) por instrução.
    uses: Vec<Vec<bool>>,
}

impl Liveness {
    pub(crate) fn analyze(func: &FunctionInfo) -> Option<Self> {
        let instructions = decode_all(func)?;
        let reg_count = usize::from(func.reg_count);
        let slots = reg_count + 1;
        let acc = reg_count;
        let count = instructions.len();
        let mut index_by_pc = HashMap::with_capacity(count);
        for (index, instruction) in instructions.iter().enumerate() {
            index_by_pc.insert(instruction.pc, index);
        }

        let mut uses = Vec::with_capacity(count);
        let mut defs = Vec::with_capacity(count);
        let mut successors: Vec<Vec<usize>> = Vec::with_capacity(count);
        for (index, instruction) in instructions.iter().enumerate() {
            let (use_bits, def_bits) = use_def(instruction, reg_count);
            uses.push(use_bits);
            defs.push(def_bits);
            let mut next = Vec::new();
            let fallthrough = || {
                if instruction.next_pc < func.code.len() {
                    Some(index + 1)
                } else {
                    None
                }
            };
            match instruction.op {
                Op::Jump => {
                    let target = target_index(&index_by_pc, instruction.args[0] as usize)?;
                    next.push(target);
                }
                Op::JumpIfFalse
                | Op::JumpIfTrue
                | Op::JumpIfNullish
                | Op::JumpIfNotUndefined => {
                    let target = target_index(&index_by_pc, instruction.args[0] as usize)?;
                    next.push(target);
                    if let Some(fall) = fallthrough() {
                        next.push(fall);
                    }
                }
                Op::IteratorNext => {
                    // `IteratorNext` também tem um operando de salto.
                    if let Some(target) = index_by_pc.get(&(instruction.args[2] as usize)) {
                        next.push(*target);
                    }
                    if let Some(fall) = fallthrough() {
                        next.push(fall);
                    }
                }
                Op::Return | Op::Throw => {}
                _ => {
                    if let Some(fall) = fallthrough() {
                        next.push(fall);
                    }
                }
            }
            successors.push(next);
        }

        let mut live_in_bits = vec![vec![false; slots]; count];
        loop {
            let mut changed = false;
            for index in (0..count).rev() {
                let mut out = vec![false; slots];
                for &succ in &successors[index] {
                    for bit in 0..slots {
                        out[bit] |= live_in_bits[succ][bit];
                    }
                }
                let mut inn = uses[index].clone();
                for bit in 0..slots {
                    if !defs[index][bit] && out[bit] {
                        inn[bit] = true;
                    }
                }
                if inn != live_in_bits[index] {
                    live_in_bits[index] = inn;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        let mut live_in = Vec::with_capacity(count);
        let mut acc_live_in = Vec::with_capacity(count);
        for bits in &live_in_bits {
            live_in.push(
                (0..reg_count)
                    .filter(|&reg| bits[reg])
                    .map(|reg| reg as u16)
                    .collect(),
            );
            acc_live_in.push(bits[acc]);
        }
        Some(Self {
            instructions,
            index_by_pc,
            live_in,
            acc_live_in,
            uses,
        })
    }

    pub(crate) fn index_of(&self, pc: usize) -> Option<usize> {
        self.index_by_pc.get(&pc).copied()
    }

    pub(crate) fn live_before(&self, pc: usize) -> Option<(&[u16], bool)> {
        let index = self.index_of(pc)?;
        Some((&self.live_in[index], self.acc_live_in[index]))
    }

    /// Bits de uso de registradores/acumulador na instrução `index`.
    pub(crate) fn uses(&self, index: usize) -> &[bool] {
        &self.uses[index]
    }
}

fn decode_all(func: &FunctionInfo) -> Option<Vec<Instruction>> {
    let mut instructions = Vec::new();
    let mut pc = 0usize;
    while pc < func.code.len() {
        let (op, args, len) = decode_instruction(&func.code, pc)?;
        let next_pc = pc.checked_add(len)?;
        if next_pc > func.code.len() || len == 0 {
            return None;
        }
        instructions.push(Instruction {
            pc,
            op,
            args,
            len,
            next_pc,
        });
        pc = next_pc;
    }
    Some(instructions)
}

fn target_index(index_by_pc: &HashMap<usize, usize>, target: usize) -> Option<usize> {
    index_by_pc.get(&target).copied()
}

fn set(bits: &mut [bool], index: usize) {
    if let Some(bit) = bits.get_mut(index) {
        *bit = true;
    }
}

fn use_def(instruction: &Instruction, reg_count: usize) -> (Vec<bool>, Vec<bool>) {
    use Op::*;
    let slots = reg_count + 1;
    let acc = reg_count;
    let mut uses = vec![false; slots];
    let mut defs = vec![false; slots];
    let args = &instruction.args;
    match instruction.op {
        LoadUndefined | LoadNull | LoadTrue | LoadFalse | LoadConst | LoadThis | LoadNewTarget
        | LoadArg | RestArgs | LoadName | TypeofName | NewObject | NewArray | CreateClosure
        | ImportModule | LoadSlot | DeleteName => set(&mut defs, acc),
        LoadReg | LoadRegTdz => {
            set(&mut uses, args[0] as usize);
            set(&mut defs, acc);
        }
        StoreReg => {
            set(&mut uses, acc);
            set(&mut defs, args[0] as usize);
        }
        LoadTdz => set(&mut defs, args[0] as usize),
        StoreName | InitName | StoreSlot | InitSlot | Throw | Return | Yield => {
            set(&mut uses, acc);
        }
        Add | Sub | Mul | Div | Mod | Pow | BitOr | BitXor | BitAnd | Shl | Shr | Ushr | Eq
        | Ne | StrictEq | StrictNe | Lt | Le | Gt | Ge | Instanceof | In => {
            set(&mut uses, args[0] as usize);
            set(&mut uses, acc);
            set(&mut defs, acc);
        }
        Neg | Pos | Not | BitNot | Typeof | Void | Inc | Dec | ToNumber | ToString
        | ToPropertyKey => {
            set(&mut uses, acc);
            set(&mut defs, acc);
        }
        Jump | PushScope | PopScope | PopWith | PushScopeSlots | DeclareVar | DeclareLet
        | DeclareConst | ThrowTypeError => {}
        PushWith => set(&mut uses, args[0] as usize),
        JumpIfFalse | JumpIfTrue | JumpIfNullish | JumpIfNotUndefined => set(&mut uses, acc),
        GetProp | SetProp | DefineProp | GetElem | SetElem | DefineElem | DeleteProp
        | DeleteElem | SuperCall | SuperCallSpread | DefineGetter | DefineSetter
        | DefineGetterComputed | DefineSetterComputed | SetProto | GetProto | SetHome
        | ArraySpread | ObjectSpread | ObjectRest | ExportStar | ForInKeys => {
            for (position, kind) in operands(instruction.op).iter().enumerate() {
                if matches!(kind, OperandKind::Reg) {
                    set(&mut uses, args[position] as usize);
                }
            }
            match instruction.op {
                GetProp | GetElem | DeleteProp | DeleteElem | GetProto | ObjectRest
                | SuperCall | SuperCallSpread => {
                    set(&mut defs, acc);
                }
                SetProto | DefineProp | DefineElem | SetProp | SetElem | DefineGetter
                | DefineSetter | DefineGetterComputed | DefineSetterComputed => {
                    set(&mut uses, acc);
                }
                ForInKeys | SetHome | ArraySpread | ObjectSpread | ExportStar => {}
                _ => set(&mut uses, acc),
            }
        }
        GetSuperProp | SetSuperProp | GetSuperElem | SetSuperElem => {
            for (position, kind) in operands(instruction.op).iter().enumerate() {
                if matches!(kind, OperandKind::Reg) {
                    set(&mut uses, args[position] as usize);
                }
            }
            match instruction.op {
                GetSuperProp | GetSuperElem => set(&mut defs, acc),
                _ => set(&mut uses, acc),
            }
        }
        Call => {
            set(&mut uses, args[0] as usize);
            set(&mut uses, args[1] as usize);
            let first = args[2] as usize;
            let argc = args[3] as usize;
            for offset in 0..argc {
                set(&mut uses, first + offset);
            }
            set(&mut defs, acc);
        }
        CallSpread => {
            set(&mut uses, args[0] as usize);
            set(&mut uses, args[1] as usize);
            set(&mut uses, args[2] as usize);
            set(&mut defs, acc);
        }
        Construct => {
            set(&mut uses, args[0] as usize);
            let first = args[1] as usize;
            let argc = args[2] as usize;
            for offset in 0..argc {
                set(&mut uses, first + offset);
            }
            set(&mut defs, acc);
        }
        ConstructSpread => {
            set(&mut uses, args[0] as usize);
            set(&mut uses, args[1] as usize);
            set(&mut defs, acc);
        }
        GetIterator => {
            set(&mut uses, args[0] as usize);
            set(&mut defs, args[1] as usize);
        }
        IteratorNext => {
            // `Some` escreve ac e `args[1]`; `None` preserva ac e desvia.
            // `args[1]` é uso conservador: o valor antigo pode sobreviver no
            // caminho `None`.
            set(&mut uses, args[0] as usize);
            set(&mut uses, args[1] as usize);
            set(&mut uses, acc);
            set(&mut defs, args[1] as usize);
            set(&mut defs, acc);
        }
        IteratorClose => {
            set(&mut uses, args[0] as usize);
        }
        IteratorRest => {
            set(&mut uses, args[0] as usize);
            set(&mut defs, args[1] as usize);
            set(&mut defs, acc);
        }
        ArrayAppend => {
            set(&mut uses, args[0] as usize);
            set(&mut uses, acc);
        }
        ArrayAppendHole | ArraySetLength => {
            set(&mut uses, args[0] as usize);
        }
        _ => {
            for (position, kind) in operands(instruction.op).iter().enumerate() {
                if matches!(kind, OperandKind::Reg) {
                    set(&mut uses, args[position] as usize);
                }
            }
            set(&mut uses, acc);
        }
    }
    (uses, defs)
}
