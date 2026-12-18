use std::fmt;
use std::num::NonZeroU32;

/// Índice estável de uma célula no heap (ADR 0001).
///
/// O valor `0` é reservado para "sem célula"; um `CellId` válido é sempre
/// maior que zero. Um GC que move células só atualiza a tabela de endereços do
/// heap, portanto os `Value` existentes que guardam `CellId` continuam válidos.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct CellId(NonZeroU32);

impl CellId {
    /// Cria um `CellId` a partir de um índice; `0` retorna `None`.
    pub const fn new(index: u32) -> Option<Self> {
        match NonZeroU32::new(index) {
            Some(index) => Some(Self(index)),
            None => None,
        }
    }

    /// Retorna o índice numérico da célula (sempre maior que zero).
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

impl fmt::Debug for CellId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CellId({})", self.0)
    }
}
