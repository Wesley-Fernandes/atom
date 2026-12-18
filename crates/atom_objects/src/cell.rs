use atom_gc::{CellData, CellKind, Heap, Tracer};

use crate::{ArrayData, ObjectData, StringData};

/// Payload de célula usado pelas estruturas de `atom_objects`.
#[derive(Debug)]
pub enum HeapCell {
    String(StringData),
    Object(ObjectData),
    Array(ArrayData),
}

impl CellData for HeapCell {
    fn kind(&self) -> CellKind {
        match self {
            Self::String(_) => CellKind::String,
            Self::Object(_) => CellKind::Object,
            Self::Array(_) => CellKind::Array,
        }
    }

    fn trace(&self, tracer: &mut Tracer) {
        match self {
            Self::String(string) => string.trace(tracer),
            Self::Object(object) => object.trace(tracer),
            Self::Array(array) => array.trace(tracer),
        }
    }
}

/// Heap do ATOM com payload de strings, objetos e arrays.
pub type JsHeap = Heap<HeapCell>;
