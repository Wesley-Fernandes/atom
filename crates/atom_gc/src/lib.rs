//! Heap, alocação de células, handles e coletor de lixo do ATOM (MEM-02 a MEM-04).
//!
//! O heap é genérico no payload (`CellData`), para que `atom_objects` defina
//! strings, objetos e arrays sem inverter a dependência `value -> gc -> objects`.
//! Referências são sempre `CellId`; raízes são explícitas em `RootSet`,
//! `HandleScope` e `Handle`.

mod cell;
mod heap;
mod roots;
#[cfg(test)]
mod tests;

pub use cell::{Cell, CellData, CellKind, Relocator, Tracer, write_ref};
pub use heap::{CollectionStats, GcError, Heap};
pub use roots::{Handle, HandleScope, RootArray, RootGuard, RootSet, SlotArray};
