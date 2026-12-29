/// Tipo lógico de um slot em um safepoint para GC e desotimização (OPT-05, OPT-08).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum SlotKind {
    Value = 0,
    Int32 = 1,
    Double = 2,
    Bool = 3,
}

impl TryFrom<u32> for SlotKind {
    type Error = ();

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Value),
            1 => Ok(Self::Int32),
            2 => Ok(Self::Double),
            3 => Ok(Self::Bool),
            _ => Err(()),
        }
    }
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

/// Vivência de um ponto de bytecode, usada para restaurar o frame ao sair do OSR.
#[derive(Debug, Clone)]
pub struct LiveSite {
    pub pc: u32,
    pub live_regs: Vec<u16>,
    pub acc_live: bool,
}

/// Metadados de uma região OSR compilada.
#[derive(Debug, Clone)]
pub struct OsrMeta {
    /// PC do cabeçalho do laço onde o código nativo começa.
    pub header_pc: u32,
    /// Registradores que precisam ser copiados do frame para o buffer nativo
    /// (vivos na entrada e lidos ou escritos pela região).
    pub entry_regs: Vec<u16>,
    /// O acumulador está vivo na entrada do laço e é `int32`.
    pub acc_live_in: bool,
    /// Vivência de cada instrução da função, indexada por PC.
    pub liveness: Vec<LiveSite>,
    /// Registradores que a região pode escrever nativamente.
    pub written_regs: Vec<u16>,
}

impl OsrMeta {
    /// Localiza a vivência de um PC de retomada.
    pub fn live_at(&self, pc: u32) -> Option<&LiveSite> {
        self.liveness.iter().find(|site| site.pc == pc)
    }
}

/// Tipo do valor no acumulador ao sair de uma região OSR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitValueKind {
    None,
    Int32,
    Bool,
}

/// Resultado de uma tentativa de execução no JIT (com fallback/deopt seguro).
#[derive(Debug, Clone, PartialEq)]
pub enum JitExecOutcome {
    Returned(i64),
    Deopt {
        resume_pc: u32,
    },
    DeoptAtPc {
        resume_pc: u32,
    },
    DeoptAfterCall {
        resume_pc: u32,
    },
    OsrExit {
        resume_pc: u32,
        value_kind: ExitValueKind,
        deoptimized: bool,
    },
    Unsupported(String),
}
