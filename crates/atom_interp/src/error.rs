//! Erros de execução do interpretador (BC-02).

use std::fmt;

use atom_bytecode::Op;

/// Falha de execução do bytecode.
///
/// As variantes carregam o `pc` quando útil para diagnóstico; exceções
/// lançadas por JavaScript (`throw`) terão representação própria na BC-06.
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
    /// Constante cujo tipo ainda não é suportado pelo interpretador.
    UnsupportedConstant { pc: usize, index: u32 },
    /// Constante referenciada não existe no pool.
    InvalidConstant { pc: usize, index: u32 },
    /// Operação numérica recebeu um valor que ainda não pode ser convertido.
    NotNumeric { pc: usize, op: Op },
    /// Não há frame ativo para executar a instrução.
    MissingFrame,
    /// `run` foi chamado com frames ainda empilhados.
    StackNotEmpty,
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
            Self::UnsupportedConstant { pc, index } => {
                write!(f, "constante {index} ainda não suportada em pc {pc}")
            }
            Self::InvalidConstant { pc, index } => {
                write!(f, "constante {index} fora da faixa em pc {pc}")
            }
            Self::NotNumeric { pc, op } => {
                write!(f, "operando não numérico em {op:?} no pc {pc}")
            }
            Self::MissingFrame => f.write_str("sem frame de execução ativo"),
            Self::StackNotEmpty => f.write_str("pilha de execução não está vazia"),
        }
    }
}

impl std::error::Error for RuntimeError {}
