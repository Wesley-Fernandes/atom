//! Objetos, strings e arrays do ATOM (MEM-05 a MEM-07).
//!
//! O payload de célula (`HeapCell`) é interpretado pelo `atom_gc`; strings,
//! objetos e arrays guardam referências como `CellId`/`Value` e implementam a
//! travessia de marcação. Chaves de propriedade e strings permanecem em
//! unidades UTF-16, sem conversão para `String` do Rust dentro do motor.

mod array;
mod bigint;
mod cell;
mod error;
mod function;
mod host;
mod interner;
mod key;
mod object;
mod shape;
mod string;
mod symbol;

#[cfg(test)]
mod array_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod object_tests;
#[cfg(test)]
mod string_tests;

pub use array::{
    ArrayData, ElementsKind, alloc_array, array_delete, array_delete_named, array_get,
    array_get_named, array_is_holey, array_kind, array_length, array_named_keys, array_set,
    array_set_length, array_set_named,
};
pub use bigint::BigIntData;
pub use cell::{HeapCell, JsHeap};
pub use error::ObjectError;
pub use function::{FunctionData, LAZY_LENGTH, LAZY_NAME, LAZY_PROTOTYPE};
pub use host::{
    BuiltinHost, BuiltinIntrinsics, BuiltinIterable, BuiltinPayload, HostError, IndexedWrite,
    NativeFn, PrimitiveHint, PropertyDescriptor,
};
pub use interner::StringInterner;
pub use key::PropertyKey;
pub use object::{
    ObjectData, alloc_function, alloc_object, function_data, function_data_mut, object_delete,
    object_get, object_get_slot, object_has_own, object_own_keys, object_set, object_set_slot,
    object_shape_id,
};
pub use shape::{ShapeId, ShapeTable};
pub use string::{
    LinearStorage, LinearString, StringData, alloc_string, concat_strings, string_len,
    string_unit_at, string_units,
};
pub use symbol::SymbolData;
