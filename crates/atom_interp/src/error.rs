//! Erros de execução do interpretador (BC-02 em diante).

use std::fmt;

use atom_bytecode::Op;
use atom_gc::GcError;
use atom_objects::ObjectError;
use atom_value::Value;

/// Falha de execução do bytecode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    /// A pilha lógica de frames atingiu o limite configurado.
    StackOverflow,
    /// O bytecode não passou na verificação estrutural.
    InvalidBytecode(String),
    /// Registrador fora do número de registradores do frame.
    InvalidRegister { pc: usize, register: u16 },
    /// Opcode desconhecido no fluxo de bytes.
    UnsupportedOpcode { pc: usize, opcode: u8 },
    /// Instrução reconhecida, mas cuja semântica ainda não foi implementada.
    UnsupportedInstruction { pc: usize, op: Op },
    /// Constante referenciada não existe no pool.
    InvalidConstant { pc: usize, index: u32 },
    /// Coerção ou operação inválida para o tipo recebido (`TypeError`).
    TypeError(String),
    /// Nome não resolvido (`ReferenceError`).
    ReferenceError(String),
    /// Valor fora da faixa permitida (`RangeError`).
    RangeError(String),
    /// Erro de sintaxe em `eval`/`Function` (`SyntaxError`).
    SyntaxError(String),
    /// Valor JavaScript lançado por `throw` enquanto se propaga (interno).
    Thrown(Value),
    /// Exceção JavaScript que chegou ao topo sem tratamento.
    Uncaught {
        name: String,
        message: String,
        stack: Vec<String>,
    },
    /// Memória do heap esgotada durante uma alocação.
    OutOfMemory,
    /// Falha da camada de strings/objetos do heap.
    Object(ObjectError),
    /// Não há frame ativo para executar a instrução.
    MissingFrame,
    /// `run` foi chamado com frames ainda empilhados.
    StackNotEmpty,
}

impl From<GcError> for RuntimeError {
    fn from(_: GcError) -> Self {
        Self::OutOfMemory
    }
}

impl From<ObjectError> for RuntimeError {
    fn from(error: ObjectError) -> Self {
        Self::Object(error)
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StackOverflow => f.write_str("estouro da pilha de execução"),
            Self::InvalidBytecode(message) => write!(f, "bytecode inválido: {message}"),
            Self::InvalidRegister { pc, register } => {
                write!(f, "registrador {register} fora da faixa em pc {pc}")
            }
            Self::UnsupportedOpcode { pc, opcode } => {
                write!(f, "opcode {opcode} inválido em pc {pc}")
            }
            Self::UnsupportedInstruction { pc, op } => {
                write!(f, "instrução {op:?} ainda não suportada em pc {pc}")
            }
            Self::InvalidConstant { pc, index } => {
                write!(f, "constante {index} fora da faixa em pc {pc}")
            }
            Self::TypeError(message) => write!(f, "TypeError: {message}"),
            Self::ReferenceError(message) => write!(f, "ReferenceError: {message}"),
            Self::RangeError(message) => write!(f, "RangeError: {message}"),
            Self::SyntaxError(message) => write!(f, "SyntaxError: {message}"),
            Self::Thrown(value) => write!(f, "exceção lançada: {value:?}"),
            Self::Uncaught {
                name,
                message,
                stack,
            } => {
                if message.is_empty() {
                    write!(f, "{name}")?;
                } else {
                    write!(f, "{name}: {message}")?;
                }
                for line in stack {
                    write!(f, "\n    at {line}")?;
                }
                Ok(())
            }
            Self::OutOfMemory => f.write_str("memória do heap esgotada"),
            Self::Object(error) => write!(f, "erro de objeto: {error}"),
            Self::MissingFrame => f.write_str("sem frame de execução ativo"),
            Self::StackNotEmpty => f.write_str("pilha de execução não está vazia"),
        }
    }
}

impl std::error::Error for RuntimeError {}
