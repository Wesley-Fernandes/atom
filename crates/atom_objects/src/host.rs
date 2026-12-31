use std::any::Any;
use std::fmt;

use atom_gc::{Relocator, RootSet, Tracer};
use atom_value::{CellId, Value};

use crate::{JsHeap, ObjectError, PropertyKey, ShapeTable};

/// Instantâneo de um objeto iterável nativo (`Map`/`Set`) para o protocolo de iteração.
#[derive(Debug, Clone)]
pub enum BuiltinIterable {
    /// Coleção de valores (iteração de `Set`).
    Values(Vec<Value>),
    /// Coleção de pares chave/valor (iteração de `Map`).
    Entries(Vec<(Value, Value)>),
}

/// Plano de escrita indexada devolvido por um payload exótico (ex.: `TypedArray`).
///
/// A escrita acontece em duas fases para evitar empréstimo duplo do heap: o
/// payload do objeto calcula o plano; o buffer grava os bytes depois.
#[derive(Debug, Clone, Copy)]
pub struct IndexedWrite {
    /// Célula do buffer alvo.
    pub buffer: CellId,
    /// Deslocamento em bytes dentro do buffer.
    pub offset: usize,
    /// Quantidade de bytes válidos em `bytes` (`0` = escrita ignorada).
    pub len: u8,
    /// Bytes codificados conforme o tipo do elemento.
    pub bytes: [u8; 8],
}

/// Payload extensível de objetos nativos da biblioteca padrão (`Map`, `Set`,
/// `RegExp`, `Date`, `ArrayBuffer`, `TypedArray`, `Proxy`, etc.).
pub trait BuiltinPayload: fmt::Debug + Any {
    fn trace(&self, tracer: &mut Tracer);

    fn trace_ephemerons(&self, _out: &mut Vec<(CellId, Value)>) {}

    fn sweep_weak(&mut self, _alive: &dyn Fn(CellId) -> bool) {}

    /// Reescreve referências guardadas no payload depois de uma coleta móvel.
    fn update_refs(&mut self, _relocator: &Relocator) {}

    /// Itens iteráveis da coleção (`None` quando o payload não é iterável).
    fn iterable_snapshot(&self) -> Option<BuiltinIterable> {
        None
    }

    /// `true` se o payload trata acesso por índice inteiro (ex.: `TypedArray`).
    fn supports_indexed(&self) -> bool {
        false
    }

    /// Leitura de índice canônico. `None` = payload não trata índices.
    fn indexed_get(&self, _heap: &JsHeap, _index: u32) -> Option<Result<Value, HostError>> {
        None
    }

    /// Prepara uma escrita indexada. `None` = payload não trata índices.
    fn indexed_write(&self, _index: u32, _value: f64) -> Option<Result<IndexedWrite, HostError>> {
        None
    }

    /// Grava bytes em um armazenamento (ex.: `ArrayBuffer`). `Ok(true)` se tratado.
    fn write_bytes_at(&mut self, _offset: usize, _bytes: &[u8]) -> Result<bool, HostError> {
        Ok(false)
    }

    fn as_any(&self) -> &dyn Any;

    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Dica de conversão para `ToPrimitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveHint {
    Default,
    Number,
    String,
}

/// Erro retornado pelas operações do host e das funções nativas.
#[derive(Debug, Clone, PartialEq)]
pub enum HostError {
    TypeError(String),
    RangeError(String),
    ReferenceError(String),
    SyntaxError(String),
    Error(String),
    Thrown(Value),
    OutOfMemory,
}

impl From<ObjectError> for HostError {
    fn from(err: ObjectError) -> Self {
        match err {
            ObjectError::OutOfMemory => Self::OutOfMemory,
            other => Self::TypeError(other.to_string()),
        }
    }
}

impl From<atom_gc::GcError> for HostError {
    fn from(_: atom_gc::GcError) -> Self {
        Self::OutOfMemory
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TypeError(msg) => write!(f, "TypeError: {msg}"),
            Self::RangeError(msg) => write!(f, "RangeError: {msg}"),
            Self::ReferenceError(msg) => write!(f, "ReferenceError: {msg}"),
            Self::SyntaxError(msg) => write!(f, "SyntaxError: {msg}"),
            Self::Error(msg) => write!(f, "Error: {msg}"),
            Self::Thrown(_) => f.write_str("Thrown value"),
            Self::OutOfMemory => f.write_str("OutOfMemory"),
        }
    }
}

impl std::error::Error for HostError {}

/// Assinatura de uma função nativa registrada por `atom_builtins`.
pub type NativeFn = fn(&mut dyn BuiltinHost, Value, &[Value]) -> Result<Value, HostError>;

/// Descritor de propriedade usado em `Object.defineProperty` / `getOwnPropertyDescriptor`.
#[derive(Debug, Clone, Copy, Default)]
pub struct PropertyDescriptor {
    pub value: Option<Value>,
    pub writable: Option<bool>,
    pub enumerable: Option<bool>,
    pub configurable: Option<bool>,
    pub get: Option<Value>,
    pub set: Option<Value>,
}

/// Protótipos e construtores intrínsecos compartilhados entre `atom_builtins` e o motor.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinIntrinsics {
    pub object_proto: Value,
    pub function_proto: Value,
    pub array_proto: Value,
    pub string_proto: Value,
    pub number_proto: Value,
    pub boolean_proto: Value,
    pub symbol_proto: Value,
    pub bigint_proto: Value,
    pub error_proto: Value,
    pub type_error_proto: Value,
    pub range_error_proto: Value,
    pub reference_error_proto: Value,
    pub syntax_error_proto: Value,
    pub regexp_proto: Value,
    pub date_proto: Value,
    pub map_proto: Value,
    pub set_proto: Value,
    pub weakmap_proto: Value,
    pub weakset_proto: Value,
    pub weakref_proto: Value,
    pub finalization_registry_proto: Value,
    pub array_buffer_proto: Value,
    pub shared_array_buffer_proto: Value,
    pub data_view_proto: Value,
    pub promise_proto: Value,
    pub generator_proto: Value,
    /// Protótipo do `Buffer` instalado pela camada Node, quando disponível.
    pub buffer_proto: Value,
}

impl Default for BuiltinIntrinsics {
    fn default() -> Self {
        Self {
            object_proto: Value::UNDEFINED,
            function_proto: Value::UNDEFINED,
            array_proto: Value::UNDEFINED,
            string_proto: Value::UNDEFINED,
            number_proto: Value::UNDEFINED,
            boolean_proto: Value::UNDEFINED,
            symbol_proto: Value::UNDEFINED,
            bigint_proto: Value::UNDEFINED,
            error_proto: Value::UNDEFINED,
            type_error_proto: Value::UNDEFINED,
            range_error_proto: Value::UNDEFINED,
            reference_error_proto: Value::UNDEFINED,
            syntax_error_proto: Value::UNDEFINED,
            regexp_proto: Value::UNDEFINED,
            date_proto: Value::UNDEFINED,
            map_proto: Value::UNDEFINED,
            set_proto: Value::UNDEFINED,
            weakmap_proto: Value::UNDEFINED,
            weakset_proto: Value::UNDEFINED,
            weakref_proto: Value::UNDEFINED,
            finalization_registry_proto: Value::UNDEFINED,
            array_buffer_proto: Value::UNDEFINED,
            shared_array_buffer_proto: Value::UNDEFINED,
            data_view_proto: Value::UNDEFINED,
            promise_proto: Value::UNDEFINED,
            generator_proto: Value::UNDEFINED,
            buffer_proto: Value::UNDEFINED,
        }
    }
}

/// Interface entre `atom_builtins` e o interpretador (`atom_interp`).
///
/// Mantém `atom_builtins` e `atom_interp` desacoplados: ambos dependem apenas
/// de `atom_objects`.
pub trait BuiltinHost {
    fn roots(&self) -> &RootSet;
    fn heap(&self) -> &JsHeap;
    fn heap_mut(&mut self) -> &mut JsHeap;
    fn shapes_mut(&mut self) -> &mut ShapeTable;

    fn collect_gc(&mut self) -> usize;

    fn intern_utf8(&mut self, text: &str) -> Result<Value, HostError>;
    fn intern_utf16(&mut self, units: &[u16]) -> Result<Value, HostError>;
    fn alloc_string(&mut self, units: &[u16]) -> Result<Value, HostError>;
    fn string_units(&self, value: Value) -> Option<Vec<u16>>;
    fn concat_strings(&mut self, left: Value, right: Value) -> Result<Value, HostError>;

    fn alloc_object(&mut self, proto: Value) -> Result<Value, HostError>;
    fn alloc_array(&mut self, len: usize) -> Result<Value, HostError>;
    fn alloc_builtin(
        &mut self,
        payload: Box<dyn BuiltinPayload>,
        proto: Value,
    ) -> Result<Value, HostError>;

    fn get_property(&mut self, object: Value, key: &PropertyKey) -> Result<Value, HostError>;
    fn set_property(
        &mut self,
        object: Value,
        key: &PropertyKey,
        value: Value,
    ) -> Result<bool, HostError>;
    fn has_property(&mut self, object: Value, key: &PropertyKey) -> Result<bool, HostError>;
    fn has_own_property(&self, object: Value, key: &PropertyKey) -> bool;
    fn delete_property(&mut self, object: Value, key: &PropertyKey) -> Result<bool, HostError>;
    fn own_keys(&mut self, object: Value) -> Result<Vec<PropertyKey>, HostError>;
    fn define_own_property(
        &mut self,
        object: Value,
        key: &PropertyKey,
        desc: PropertyDescriptor,
    ) -> Result<bool, HostError>;
    fn get_own_property_descriptor(
        &mut self,
        object: Value,
        key: &PropertyKey,
    ) -> Option<PropertyDescriptor>;

    fn get_prototype(&self, object: Value) -> Value;
    fn set_prototype(&mut self, object: Value, proto: Value) -> Result<bool, HostError>;

    fn register_native(
        &mut self,
        name: &str,
        length: u16,
        is_constructor: bool,
        func: NativeFn,
    ) -> Result<Value, HostError>;
    fn call(&mut self, callee: Value, this: Value, args: &[Value]) -> Result<Value, HostError>;
    fn construct(
        &mut self,
        callee: Value,
        args: &[Value],
        new_target: Value,
    ) -> Result<Value, HostError>;
    fn is_callable(&self, value: Value) -> bool;
    fn is_constructor(&self, value: Value) -> bool;
    fn is_object(&self, value: Value) -> bool;

    fn to_boolean(&self, value: Value) -> bool;
    fn to_number(&mut self, value: Value) -> Result<f64, HostError>;
    fn to_string(&mut self, value: Value) -> Result<Value, HostError>;
    fn to_primitive(&mut self, value: Value, hint: PrimitiveHint) -> Result<Value, HostError>;
    fn to_property_key(&mut self, value: Value) -> Result<PropertyKey, HostError>;

    fn global_object(&self) -> Value;
    fn intrinsics(&self) -> &BuiltinIntrinsics;
    fn intrinsics_mut(&mut self) -> &mut BuiltinIntrinsics;

    fn enqueue_microtask(&mut self, job: Value, args: Vec<Value>) -> Result<(), HostError>;
    fn print(&mut self, text: &str);
    fn next_symbol_id(&mut self) -> u64;
    fn eval_expression(&mut self, source: &str) -> Result<Value, HostError>;
    fn eval_script(&mut self, source: &str) -> Result<Value, HostError>;
}
