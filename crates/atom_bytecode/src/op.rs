//! Conjunto de instruções do ATOM (ADR 0003): registradores + acumulador.

/// Tipo de operando codificado no fluxo de bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperandKind {
    /// Registrador local (`u16`).
    Reg,
    /// Índice de constante, nome, função ou inteiro sem sinal (`u32`).
    Index,
    /// Destino de salto: deslocamento absoluto em bytes (`u32`).
    Jump,
    /// Slot de feedback (`u16`).
    Slot,
    /// Contagem ou índice pequeno (`u16`).
    U16,
}

impl OperandKind {
    /// Tamanho em bytes do operando.
    pub const fn width(self) -> usize {
        match self {
            Self::Reg | Self::Slot | Self::U16 => 2,
            Self::Index | Self::Jump => 4,
        }
    }
}

/// Opcode de uma instrução do ATOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Op {
    LoadUndefined = 0,
    LoadNull,
    LoadTrue,
    LoadFalse,
    LoadConst,
    LoadReg,
    StoreReg,
    LoadName,
    StoreName,
    InitName,
    DeleteName,
    DeclareVar,
    DeclareLet,
    DeclareConst,
    PushScope,
    PopScope,
    PushWith,
    PopWith,
    LoadThis,
    LoadNewTarget,
    LoadArg,
    RestArgs,
    TypeofName,
    NewObject,
    NewArray,
    ArrayAppend,
    ArrayAppendHole,
    ArraySetLength,
    ArraySpread,
    ObjectSpread,
    GetProp,
    SetProp,
    DefineProp,
    GetElem,
    SetElem,
    DefineElem,
    DeleteProp,
    DeleteElem,
    SetProto,
    GetProto,
    SetHome,
    GetSuperProp,
    SetSuperProp,
    GetSuperElem,
    SetSuperElem,
    SuperCall,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
    Ushr,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    Instanceof,
    In,
    Neg,
    Pos,
    Not,
    BitNot,
    Typeof,
    Void,
    Inc,
    Dec,
    ToNumber,
    ToString,
    ToPropertyKey,
    Jump,
    JumpIfFalse,
    JumpIfTrue,
    JumpIfNullish,
    JumpIfNotUndefined,
    Throw,
    Return,
    CreateClosure,
    Call,
    CallSpread,
    Construct,
    ConstructSpread,
    GetIterator,
    IteratorNext,
    IteratorClose,
    IteratorRest,
    Yield,
    ImportModule,
    // Extensões usadas pelo compilador da Fase 3.
    SuperCallSpread,
    DefineGetter,
    DefineSetter,
    DefineGetterComputed,
    DefineSetterComputed,
    ObjectRest,
    ExportStar,
    ForInKeys,
    /// Grava a sentinela de TDZ no registrador indicado.
    LoadTdz,
    /// Lê o registrador e lança `ReferenceError` se ainda estiver em TDZ.
    LoadRegTdz,
    /// Lança `TypeError` com a mensagem de uma constante string.
    ThrowTypeError,
    /// Empilha escopo com tabela de slots indexada (chave, quantidade).
    PushScopeSlots,
    /// Lê um slot de ambiente (`key`, `slot`, nome da constante).
    LoadSlot,
    /// Atribui ao slot de ambiente, checando TDZ (`key`, `slot`, nome).
    StoreSlot,
    /// Inicializa um slot de ambiente (`key`, `slot`).
    InitSlot,
    /// Marcador fora da faixa de opcodes válidos.
    Last,
}

use OperandKind::{Index, Jump as J, Reg as R, Slot as S, U16};

const NONE: &[OperandKind] = &[];
const IDX: &[OperandKind] = &[Index];
const JM: &[OperandKind] = &[J];
const RG: &[OperandKind] = &[R];
const U16_ONE: &[OperandKind] = &[U16];
const IDX_SLOT: &[OperandKind] = &[Index, S];
const REG_IDX: &[OperandKind] = &[R, Index];
const REG_REG: &[OperandKind] = &[R, R];
const REG_SLOT: &[OperandKind] = &[R, S];
const REG_REG_SLOT: &[OperandKind] = &[R, R, S];
const REG_IDX_SLOT: &[OperandKind] = &[R, Index, S];
const REG_NUM: &[OperandKind] = &[R, Index];
const ITER_NEXT: &[OperandKind] = &[R, R, J];
const CALL: &[OperandKind] = &[R, R, R, U16, S];
const CALL_SPREAD: &[OperandKind] = &[R, R, R, S];
const CONSTRUCT: &[OperandKind] = &[R, R, U16, S];
const CONSTRUCT_SPREAD: &[OperandKind] = &[R, R, S];
const SUPER_CALL: &[OperandKind] = &[R, S];
const U16_U16: &[OperandKind] = &[U16, U16];
const SLOT_OP: &[OperandKind] = &[U16, U16, Index];

/// Metadados de operandos de um opcode, na ordem de emissão.
#[inline]
pub fn operands(op: Op) -> &'static [OperandKind] {
    use Op::*;
    match op {
        LoadUndefined | LoadNull | LoadTrue | LoadFalse | PushScope | PopScope | PopWith
        | LoadThis | LoadNewTarget | NewObject | NewArray | ArrayAppendHole | Neg | Pos | Not
        | BitNot | Typeof | Void | Inc | Dec | ToNumber | ToString | ToPropertyKey | Throw
        | Return | Yield => NONE,
        Add | Sub | Mul | Div | Mod | Pow | BitOr | BitXor | BitAnd | Shl | Shr | Ushr | Eq
        | Ne | StrictEq | StrictNe | Lt | Le | Gt | Ge | Instanceof | In | IteratorClose => RG,
        LoadConst | CreateClosure | ImportModule | DeleteName | DeclareVar | DeclareLet
        | DeclareConst | LoadName | StoreName | InitName | TypeofName | ThrowTypeError => IDX,
        LoadReg | StoreReg | PushWith | ArrayAppend | GetProto | SetProto | LoadTdz => RG,
        LoadRegTdz => REG_IDX,
        PushScopeSlots | InitSlot => U16_U16,
        LoadSlot | StoreSlot => SLOT_OP,
        LoadArg | RestArgs => U16_ONE,
        Jump | JumpIfFalse | JumpIfTrue | JumpIfNullish | JumpIfNotUndefined => JM,
        ArraySetLength => REG_NUM,
        ArraySpread | IteratorRest | SetHome | DefineElem | DeleteElem | GetIterator
        | ObjectRest | ExportStar | ForInKeys | ObjectSpread | DefineGetterComputed
        | DefineSetterComputed => REG_REG,
        DefineProp | DeleteProp | DefineGetter | DefineSetter => REG_IDX,
        GetProp | SetProp => REG_IDX_SLOT,
        GetElem | SetElem => REG_REG_SLOT,
        GetSuperProp | SetSuperProp => IDX_SLOT,
        GetSuperElem | SetSuperElem => REG_SLOT,
        SuperCall | SuperCallSpread => SUPER_CALL,
        Call => CALL,
        CallSpread => CALL_SPREAD,
        Construct => CONSTRUCT,
        ConstructSpread => CONSTRUCT_SPREAD,
        IteratorNext => ITER_NEXT,
        Last => NONE,
    }
}

/// Tamanho total em bytes da instrução (opcode + operandos).
#[inline]
pub fn instruction_len(op: Op) -> usize {
    1 + operands(op).iter().map(|kind| kind.width()).sum::<usize>()
}

/// Converte um byte em opcode. Retorna `None` acima do último opcode.
#[inline]
pub fn op_from_u8(byte: u8) -> Option<Op> {
    use Op::*;
    let op = match byte {
        0 => LoadUndefined,
        1 => LoadNull,
        2 => LoadTrue,
        3 => LoadFalse,
        4 => LoadConst,
        5 => LoadReg,
        6 => StoreReg,
        7 => LoadName,
        8 => StoreName,
        9 => InitName,
        10 => DeleteName,
        11 => DeclareVar,
        12 => DeclareLet,
        13 => DeclareConst,
        14 => PushScope,
        15 => PopScope,
        16 => PushWith,
        17 => PopWith,
        18 => LoadThis,
        19 => LoadNewTarget,
        20 => LoadArg,
        21 => RestArgs,
        22 => TypeofName,
        23 => NewObject,
        24 => NewArray,
        25 => ArrayAppend,
        26 => ArrayAppendHole,
        27 => ArraySetLength,
        28 => ArraySpread,
        29 => ObjectSpread,
        30 => GetProp,
        31 => SetProp,
        32 => DefineProp,
        33 => GetElem,
        34 => SetElem,
        35 => DefineElem,
        36 => DeleteProp,
        37 => DeleteElem,
        38 => SetProto,
        39 => GetProto,
        40 => SetHome,
        41 => GetSuperProp,
        42 => SetSuperProp,
        43 => GetSuperElem,
        44 => SetSuperElem,
        45 => SuperCall,
        46 => Add,
        47 => Sub,
        48 => Mul,
        49 => Div,
        50 => Mod,
        51 => Pow,
        52 => BitOr,
        53 => BitXor,
        54 => BitAnd,
        55 => Shl,
        56 => Shr,
        57 => Ushr,
        58 => Eq,
        59 => Ne,
        60 => StrictEq,
        61 => StrictNe,
        62 => Lt,
        63 => Le,
        64 => Gt,
        65 => Ge,
        66 => Instanceof,
        67 => In,
        68 => Neg,
        69 => Pos,
        70 => Not,
        71 => BitNot,
        72 => Typeof,
        73 => Void,
        74 => Inc,
        75 => Dec,
        76 => ToNumber,
        77 => ToString,
        78 => ToPropertyKey,
        79 => Jump,
        80 => JumpIfFalse,
        81 => JumpIfTrue,
        82 => JumpIfNullish,
        83 => JumpIfNotUndefined,
        84 => Throw,
        85 => Return,
        86 => CreateClosure,
        87 => Call,
        88 => CallSpread,
        89 => Construct,
        90 => ConstructSpread,
        91 => GetIterator,
        92 => IteratorNext,
        93 => IteratorClose,
        94 => IteratorRest,
        95 => Yield,
        96 => ImportModule,
        97 => SuperCallSpread,
        98 => DefineGetter,
        99 => DefineSetter,
        100 => DefineGetterComputed,
        101 => DefineSetterComputed,
        102 => ObjectRest,
        103 => ExportStar,
        104 => ForInKeys,
        105 => LoadTdz,
        106 => LoadRegTdz,
        107 => ThrowTypeError,
        108 => PushScopeSlots,
        109 => LoadSlot,
        110 => StoreSlot,
        111 => InitSlot,
        _ => return None,
    };
    Some(op)
}
