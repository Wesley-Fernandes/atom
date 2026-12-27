//! Instruções, chunks, slots de feedback e disassembler do bytecode do ATOM (BC-01).
//!
//! O formato usa registradores locais (`u16`) mais um acumulador implícito. Cada
//! instrução é um opcode `u8` seguido de operandos de tamanho fixo definidos
//! pela tabela em [`op::operands`]; saltos são deslocamentos absolutos em bytes.
//! Constant pool, funções aninhadas, tabela de exceções e posições de origem
//! são imutáveis após a compilação; slots de feedback ficam separados do
//! código. O formato completo está descrito em `README.md`.

pub mod asm;
mod chunk;
mod disasm;
mod op;
#[cfg(test)]
mod tests;

pub use asm::{
    BytecodeBuilder, decode_instruction, decode_verified, read_u16, read_u32,
};
pub use chunk::{Constant, ExceptionEntry, FunctionInfo, SourcePosition, escape_utf16};
pub use disasm::{disassemble, verify};
pub use op::{Op, OperandKind, instruction_len, operands};
