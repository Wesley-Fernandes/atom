/// Tipo lógico de um slot em um safepoint para GC e desotimização (OPT-05, OPT-08).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    Value,
    Int32,
    Double,
}

/// Mapa de pilha por safepoint (OPT-05).
#[derive(Debug, Clone)]
pub struct StackMap {
    pub bytecode_pc: u32,
    pub live_slots: Vec<(u16, SlotKind)>,
}

/// Metadados de desotimização para reconstruir o frame do interpretador (OPT-08).
#[derive(Debug, Clone)]
pub struct DeoptMetadata {
    pub guard_id: u32,
    pub resume_pc: u32,
    pub stack_map: StackMap,
}

/// Ponto de entrada alternativo para On-Stack Replacement em laços quentes (OPT-07).
#[derive(Debug, Clone)]
pub struct OsrEntry {
    pub loop_header_pc: u32,
    pub native_offset: usize,
    pub live_regs: Vec<u16>,
}

/// Resultado de uma tentativa de execução no JIT (com fallback/deopt seguro).
#[derive(Debug, Clone, PartialEq)]
pub enum JitExecOutcome {
    Returned(i64),
    Deopt { resume_pc: u32 },
    Unsupported(String),
}
