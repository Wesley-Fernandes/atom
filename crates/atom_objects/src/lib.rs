//! Objetos, strings e arrays do ATOM (MEM-05 a MEM-07).
//!
//! O payload de célula (`HeapCell`) é interpretado pelo `atom_gc`; strings,
//! objetos e arrays guardam referências como `CellId`/`Value` e implementam a
//! travessia de marcação. Chaves de propriedade e strings permanecem em
//! unidades UTF-16, sem conversão para `String` do Rust dentro do motor.

mod array;
mod cell;
mod error;
mod interner;
mod key;
mod object;
mod shape;
mod string;

#[cfg(test)]
mod array_tests;
#[cfg(test)]
mod object_tests;
#[cfg(test)]
mod string_tests;

pub use array::{
    ArrayData, ElementsKind, alloc_array, array_delete, array_get, array_is_holey, array_kind,
    array_length, array_set, array_set_length,
};
pub use cell::{HeapCell, JsHeap};
pub use error::ObjectError;
pub use interner::StringInterner;
pub use key::PropertyKey;
pub use object::{
    ObjectData, alloc_object, object_delete, object_get, object_has_own, object_own_keys,
    object_set,
};
pub use shape::{ShapeId, ShapeTable};
pub use string::{
    LinearStorage, LinearString, StringData, alloc_string, concat_strings, string_len, string_units,
};
