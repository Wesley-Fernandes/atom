use atom_gc::{CellData, CellKind, Heap, Relocator, Tracer};
use atom_value::{CellId, Value};

use crate::{
    ArrayData, BigIntData, BuiltinPayload, FunctionData, ObjectData, StringData, SymbolData,
};

/// Payload de célula usado pelas estruturas de `atom_objects`.
#[derive(Debug)]
pub enum HeapCell {
    String(StringData),
    Symbol(SymbolData),
    BigInt(BigIntData),
    Object(ObjectData),
    Function(FunctionData),
    Array(ArrayData),
    Builtin(Box<dyn BuiltinPayload>),
}

impl CellData for HeapCell {
    fn kind(&self) -> CellKind {
        match self {
            Self::String(_) => CellKind::String,
            Self::Symbol(_) => CellKind::Symbol,
            Self::BigInt(_) => CellKind::BigInt,
            Self::Object(_) => CellKind::Object,
            Self::Function(_) => CellKind::Function,
            Self::Array(_) => CellKind::Array,
            Self::Builtin(_) => CellKind::Host,
        }
    }

    fn trace(&self, tracer: &mut Tracer) {
        match self {
            Self::String(string) => string.trace(tracer),
            Self::Symbol(symbol) => symbol.trace(tracer),
            Self::BigInt(_) => {}
            Self::Object(object) => object.trace(tracer),
            Self::Function(function) => function.trace(tracer),
            Self::Array(array) => array.trace(tracer),
            Self::Builtin(builtin) => builtin.trace(tracer),
        }
    }

    fn trace_ephemerons(&self, out: &mut Vec<(CellId, Value)>) {
        if let Self::Builtin(builtin) = self {
            builtin.trace_ephemerons(out);
        }
    }

    fn sweep_weak(&mut self, alive: &dyn Fn(CellId) -> bool) {
        if let Self::Builtin(builtin) = self {
            builtin.sweep_weak(alive);
        }
    }

    fn update_refs(&mut self, relocator: &Relocator) {
        match self {
            Self::String(string) => string.update_refs(relocator),
            Self::Symbol(symbol) => symbol.update_refs(relocator),
            Self::BigInt(_) => {}
            Self::Object(object) => object.update_refs(relocator),
            Self::Function(function) => function.update_refs(relocator),
            Self::Array(array) => array.update_refs(relocator),
            Self::Builtin(builtin) => builtin.update_refs(relocator),
        }
    }
}

/// Heap do ATOM com payload de strings, símbolos, bigints, objetos, arrays e builtins.
pub type JsHeap = Heap<HeapCell>;
