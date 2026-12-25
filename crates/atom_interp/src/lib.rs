//! Interpretador de bytecode do ATOM (BC-02 em diante).
//!
//! O loop executa frames empilhados em [`VmStack`] de forma iterativa, sem
//! recursão nativa para chamadas JavaScript. Cada frame guarda `pc`, função
//! compilada e slots enraizados no GC (`0` = acumulador, `1..` = registradores),
//! conforme a ADR 0004. A BC-02 cobre o formato de registradores + acumulador,
//! saltos, retorno e operações numéricas primitivas; literais de string,
//! objetos, escopos, funções, exceções e módulos chegam nas tarefas seguintes.
//! O crate não usa `unsafe` e não importa `atom_builtins`.

mod error;
mod interp;
mod ops;
mod stack;
#[cfg(test)]
mod tests;

pub use error::RuntimeError;
pub use interp::Interpreter;
pub use stack::{
    ACCUMULATOR_SLOT, DEFAULT_SLOT_LIMIT, DEFAULT_STACK_LIMIT, Frame, FrameIndex, FrameKind,
    VmStack,
};
