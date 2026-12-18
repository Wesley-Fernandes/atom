use std::fmt;

use atom_gc::GcError;

/// Erro de operação em strings, objetos ou arrays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectError {
    /// O `Value` recebido não referencia uma string.
    NotString,
    /// O `Value` recebido não referencia um objeto comum.
    NotObject,
    /// O `Value` recebido não referencia um array.
    NotArray,
    /// `ShapeId` não pertence à `ShapeTable` usada na operação.
    InvalidShape,
    /// O comprimento do array passaria do máximo de `u32`.
    LengthOverflow,
    /// O valor recebido é inválido para a operação.
    InvalidValue,
    /// Sem memória para crescer a estrutura.
    OutOfMemory,
}

impl From<GcError> for ObjectError {
    fn from(error: GcError) -> Self {
        match error {
            GcError::OutOfMemory => Self::OutOfMemory,
        }
    }
}

impl fmt::Display for ObjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotString => f.write_str("valor não é uma string"),
            Self::NotObject => f.write_str("valor não é um objeto"),
            Self::NotArray => f.write_str("valor não é um array"),
            Self::InvalidShape => f.write_str("shape inválida para a tabela"),
            Self::LengthOverflow => f.write_str("comprimento de array excede u32"),
            Self::InvalidValue => f.write_str("valor inválido para a operação"),
            Self::OutOfMemory => f.write_str("memória esgotada"),
        }
    }
}

impl std::error::Error for ObjectError {}
