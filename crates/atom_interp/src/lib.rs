//! Interpretador de bytecode do ATOM (BC-02 em diante).
//!
//! O loop executa frames empilhados em [`VmStack`] de forma iterativa, sem
//! recursão nativa para chamadas JavaScript. Cada frame guarda `pc`, função
//! compilada e slots enraizados no GC (`0` = acumulador, `1..` = registradores),
//! conforme a ADR 0004. A BC-03 adiciona literais de string no `JsHeap` do
//! interpretador, coerções completas de primitivos e os operadores da
//! especificação sobre esses valores. Objetos, escopos, funções, exceções e
//! módulos chegam nas tarefas seguintes.
//! O crate não usa `unsafe` e não importa `atom_builtins`.

#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::manual_map,
    clippy::unnecessary_lazy_evaluations,
    clippy::wrong_self_convention,
    clippy::too_many_arguments,
    clippy::only_used_in_recursion,
    clippy::single_match,
    clippy::redundant_closure,
    clippy::needless_return,
    clippy::let_and_return
)]

mod bigint;
mod builtins;
mod convert;
mod env;
mod error;
mod eval;
mod function;
mod generator;
mod host_impl;
mod ic;
mod interp;
mod iterate;
mod jit;
mod module;
mod number;
mod object;
mod ops;
mod profile;
mod promise;
mod runtime;
mod stack;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bc04;
#[cfg(test)]
mod tests_bc06_08;
#[cfg(test)]
mod tests_bc09_10;
#[cfg(test)]
mod tests_bc11_12;
mod vm_objects;
mod vm_ops;

pub use error::RuntimeError;
pub use ic::{CallIc, FeedbackVector, IcTable, PropertyIc};
pub use interp::Interpreter;
pub use jit::JitStats;
pub use profile::{FunctionProfile, Profiler};
pub use stack::{
    ACCUMULATOR_SLOT, DEFAULT_SLOT_LIMIT, DEFAULT_STACK_LIMIT, Frame, FrameIndex, FrameKind,
    VmStack,
};
