//! Representação de valores JavaScript do ATOM (MEM-01).
//!
//! `Value` ocupa 64 bits com NaN-boxing: números IEEE-754 fora da região de
//! tags e imediatos (incluindo `int32` e referências a células) empacotados em
//! NaNs quietos negativos. O layout de bits e as invariantes estão na
//! [ADR 0001](../../docs/adr/0001-valores.md).

mod cell;
mod value;

pub use cell::CellId;
pub use value::{Value, ValueError, ValueKind};

#[cfg(test)]
mod tests;
