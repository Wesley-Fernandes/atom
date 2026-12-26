//! JIT do ATOM: memória W^X, stack maps, OSR, desotimização e otimizador (OPT-05 a OPT-10).

pub mod baseline;
pub mod stackmap;
pub mod wx_memory;

#[cfg(test)]
mod tests;

pub use baseline::{CompiledJitFunction, JitCompiler, OptPassSummary, SpeculationPlan};
pub use stackmap::{DeoptMetadata, JitExecOutcome, OsrEntry, SlotKind, StackMap};
pub use wx_memory::ExecutableCode;
