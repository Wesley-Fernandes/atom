//! Estado de heap, raízes, shapes, prótotipos e funções compartilhado pelo
//! interpretador (BC-03 em diante).

use std::collections::HashMap;
use std::io::{BufWriter, Stdout, Write};
use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_gc::{RootGuard, RootSet};
use atom_objects::{
    HeapCell, JsHeap, PropertyKey, ShapeTable, StringData, StringInterner, alloc_string,
    concat_strings, string_unit_at, string_units,
};
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::convert::{
    Hint, to_boolean_value, to_number_value, to_primitive_value, to_property_key_value,
    to_string_value, typeof_value,
};

/// Chaves internas ("hidden", prefixo U+0000) pré-internadas para o caminho
/// de chamada e de objetos, evitando alocar `PropertyKey` a cada consulta.
pub(crate) struct HiddenKeys {
    pub(crate) host_native: PropertyKey,
    pub(crate) proto: PropertyKey,
}

/// Prótótipos e construtores fundamentais criados uma vez por runtime.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Intrinsics {
    pub(crate) object_proto: Value,
    pub(crate) function_proto: Value,
    pub(crate) array_proto: Value,
    pub(crate) string_proto: Value,
    pub(crate) number_proto: Value,
    pub(crate) boolean_proto: Value,
    pub(crate) error_proto: Value,
    pub(crate) type_error_proto: Value,
    pub(crate) range_error_proto: Value,
    pub(crate) reference_error_proto: Value,
    pub(crate) syntax_error_proto: Value,
    pub(crate) generator_proto: Value,
    pub(crate) generator_function_proto: Value,
    pub(crate) async_function_proto: Value,
    pub(crate) async_generator_function_proto: Value,
    pub(crate) promise_proto: Value,
}

impl Intrinsics {
    pub(crate) fn empty() -> Self {
        Self {
            object_proto: Value::UNDEFINED,
            function_proto: Value::UNDEFINED,
            array_proto: Value::UNDEFINED,
            string_proto: Value::UNDEFINED,
            number_proto: Value::UNDEFINED,
            boolean_proto: Value::UNDEFINED,
            error_proto: Value::UNDEFINED,
            type_error_proto: Value::UNDEFINED,
            range_error_proto: Value::UNDEFINED,
            reference_error_proto: Value::UNDEFINED,
            syntax_error_proto: Value::UNDEFINED,
            generator_proto: Value::UNDEFINED,
            generator_function_proto: Value::UNDEFINED,
            async_function_proto: Value::UNDEFINED,
            async_generator_function_proto: Value::UNDEFINED,
            promise_proto: Value::UNDEFINED,
        }
    }
}

/// Estado de execução compartilhado entre opcodes e frames.
pub(crate) struct Runtime {
    pub(crate) roots: RootSet,
    pub(crate) heap: JsHeap,
    pub(crate) interner: StringInterner,
    pub(crate) shapes: ShapeTable,
    pub(crate) functions: HashMap<CellId, Rc<FunctionInfo>>,
    pub(crate) generators: HashMap<CellId, crate::generator::GeneratorState>,
    pub(crate) microtasks: std::collections::VecDeque<crate::promise::Microtask>,
    pub(crate) profiler: crate::profile::Profiler,
    pub(crate) ic_table: crate::ic::IcTable,
    pub(crate) module_functions: HashMap<String, Rc<FunctionInfo>>,
    pub(crate) module_cache: HashMap<String, Value>,
    pub(crate) module_base: Option<std::path::PathBuf>,
    pub(crate) intrinsics: Intrinsics,
    pub(crate) host_intrinsics: atom_objects::BuiltinIntrinsics,
    pub(crate) host_natives: Vec<atom_objects::NativeFn>,
    pub(crate) builtin_props: HashMap<CellId, Value>,
    pub(crate) hidden_keys: HiddenKeys,
    pub(crate) next_symbol_id: u64,
    pub(crate) global_object: Value,
    pub(crate) global_env: Option<CellId>,
    /// Versão do ambiente/objeto global para invalidar caches de resolução de
    /// nomes por instrução (T1.7).
    pub(crate) global_version: u64,
    /// Profundidade de `eval` direto ativo; declarações dinâmicas dentro de
    /// `eval` também invalidam os caches de nomes.
    pub(crate) eval_depth: u32,
    pub(crate) stdout_buf: BufWriter<Stdout>,
    pins: Vec<RootGuard>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("roots", &self.roots)
            .field("global", &self.global_object)
            .field("functions", &self.functions.len())
            .finish()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.stdout_buf.flush();
    }
}

impl Runtime {
    /// Cria o runtime, os prótotipos e o objeto global.
    pub(crate) fn new(roots: RootSet) -> Self {
        let heap = JsHeap::with_roots(roots.clone());
        let interner = StringInterner::new(&roots);
        let mut runtime = Self {
            roots,
            heap,
            interner,
            shapes: ShapeTable::new(),
            functions: HashMap::new(),
            generators: HashMap::new(),
            microtasks: std::collections::VecDeque::new(),
            profiler: crate::profile::Profiler::new(
                std::env::var("ATOM_PROFILE")
                    .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
                    .unwrap_or(false),
            ),
            ic_table: crate::ic::IcTable::new(),
            module_functions: HashMap::new(),
            module_cache: HashMap::new(),
            module_base: None,
            intrinsics: Intrinsics::empty(),
            host_intrinsics: atom_objects::BuiltinIntrinsics::default(),
            host_natives: Vec::new(),
            builtin_props: HashMap::new(),
            hidden_keys: HiddenKeys {
                host_native: crate::object::hidden_key("host_native"),
                proto: crate::object::hidden_key("proto"),
            },
            next_symbol_id: 1,
            global_object: Value::UNDEFINED,
            global_env: None,
            global_version: 0,
            eval_depth: 0,
            stdout_buf: BufWriter::with_capacity(64 * 1024, std::io::stdout()),
            pins: Vec::new(),
        };
        crate::builtins::init(&mut runtime);
        runtime
    }

    pub(crate) fn flush_stdout(&mut self) {
        let _ = self.stdout_buf.flush();
    }

    /// Invalida caches de resolução de nomes globais.
    #[inline]
    pub(crate) fn bump_global_version(&mut self) {
        self.global_version = self.global_version.wrapping_add(1);
    }

    /// Devolve o objeto backing de um builtin, se a célula ainda for um
    /// `Builtin`. O GC pode liberar a célula e reutilizar o mesmo `CellId`
    /// para outro valor; a entrada antiga de `builtin_props` não pode mais
    /// redirecionar propriedades desse novo valor.
    pub(crate) fn builtin_backing(&self, cell: CellId) -> Option<Value> {
        let backing = *self.builtin_props.get(&cell)?;
        let still_builtin = matches!(
            self.heap.get(cell).map(|cell| cell.data()),
            Some(HeapCell::Builtin(_))
        );
        still_builtin.then_some(backing)
    }

    pub(crate) fn write_stdout_line(&mut self, text: &str) {
        let _ = self.stdout_buf.write_all(text.as_bytes());
        let _ = self.stdout_buf.write_all(b"\n");
    }

    pub(crate) fn roots(&self) -> &RootSet {
        &self.roots
    }

    pub(crate) fn heap(&self) -> &JsHeap {
        &self.heap
    }

    pub(crate) fn heap_mut(&mut self) -> &mut JsHeap {
        &mut self.heap
    }

    /// Fixa um valor no `RootSet` enquanto o guarda estiver vivo.
    pub(crate) fn pin(&self, value: Value) -> RootGuard {
        self.roots.pin(value)
    }

    /// Fixa um valor como raiz permanente do runtime.
    pub(crate) fn keep(&mut self, value: Value) -> Value {
        self.pins.push(self.roots.pin(value));
        value
    }

    /// Interna unidades UTF-16 e devolve a string canônica.
    pub(crate) fn intern_units(&mut self, units: &[u16]) -> Result<Value, RuntimeError> {
        self.interner
            .intern_units(&mut self.heap, units)
            .map_err(RuntimeError::from)
    }

    /// Interna texto ASCII/UTF-8 (usado por resultados fixos como `typeof`).
    pub(crate) fn intern_ascii(&mut self, text: &str) -> Result<Value, RuntimeError> {
        let units: Vec<u16> = text.encode_utf16().collect();
        self.intern_units(&units)
    }

    /// Aloca uma string linear nova a partir de unidades UTF-16.
    pub(crate) fn alloc_units(&mut self, units: &[u16]) -> Result<Value, RuntimeError> {
        alloc_string(&mut self.heap, units).map_err(RuntimeError::from)
    }

    /// Aloca uma string linear nova a partir de texto UTF-8 (borda interna).
    pub(crate) fn alloc_text(&mut self, text: &str) -> Result<Value, RuntimeError> {
        let units: Vec<u16> = text.encode_utf16().collect();
        self.alloc_units(&units)
    }

    /// Concatena duas strings do heap, criando um nó rope.
    pub(crate) fn concat_strings(
        &mut self,
        left: Value,
        right: Value,
    ) -> Result<Value, RuntimeError> {
        concat_strings(&mut self.heap, left, right).map_err(RuntimeError::from)
    }

    /// Unidades UTF-16 da string (achata ropes com pilha explícita).
    pub(crate) fn units(&self, value: Value) -> Result<Vec<u16>, RuntimeError> {
        string_units(&self.heap, value).map_err(RuntimeError::from)
    }

    /// Unidade UTF-16 em uma posição de string, sem achatar ropes.
    pub(crate) fn string_unit_at(&self, value: Value, index: usize) -> Option<u16> {
        string_unit_at(&self.heap, value, index)
    }

    /// Comprimento em unidades UTF-16 de uma string.
    pub(crate) fn string_len(&self, value: Value) -> Option<usize> {
        let cell = value.as_cell()?;
        match self.heap.get(cell).map(|cell| cell.data()) {
            Some(HeapCell::String(data)) => Some(data.len()),
            _ => None,
        }
    }

    /// Classifica uma célula de string.
    pub(crate) fn string_data(&self, value: Value) -> Option<&StringData> {
        let cell = value.as_cell()?;
        match self.heap.get(cell).map(|cell| cell.data()) {
            Some(HeapCell::String(data)) => Some(data),
            _ => None,
        }
    }

    /// Retorna `true` se o valor for uma string (célula `String`).
    pub(crate) fn is_string(&self, value: Value) -> bool {
        self.string_data(value).is_some()
    }

    /// Retorna `true` se o valor for objeto comum.
    pub(crate) fn is_object(&self, value: Value) -> bool {
        let Some(cell) = value.as_cell() else {
            return false;
        };
        matches!(
            self.heap.get(cell).map(|cell| cell.data()),
            Some(HeapCell::Object(_) | HeapCell::Function(_))
        )
    }

    /// Retorna `true` se o valor for array.
    pub(crate) fn is_array(&self, value: Value) -> bool {
        let Some(cell) = value.as_cell() else {
            return false;
        };
        matches!(
            self.heap.get(cell).map(|cell| cell.data()),
            Some(HeapCell::Array(_))
        )
    }

    /// Retorna `true` para objetos e arrays (não strings).
    pub(crate) fn is_object_like(&self, value: Value) -> bool {
        if let Some(cell) = value.as_cell() {
            return matches!(
                self.heap.get(cell).map(|cell| cell.data()),
                Some(
                    HeapCell::Object(_)
                        | HeapCell::Function(_)
                        | HeapCell::Array(_)
                        | HeapCell::Builtin(_)
                )
            );
        }
        false
    }

    /// Retorna `true` para funções JavaScript ou nativas.
    pub(crate) fn is_function(&self, value: Value) -> bool {
        crate::object::is_callable(self, value)
    }

    /// Texto de uma string interna (unidades UTF-16; para mensagens).
    pub(crate) fn string_text(&self, value: Value) -> Option<String> {
        let units = self.units(value).ok()?;
        Some(String::from_utf16_lossy(&units))
    }

    /// Chave "length" canônica.
    #[allow(dead_code)]
    pub(crate) fn length_key() -> PropertyKey {
        PropertyKey::from_utf8("length")
    }

    pub(crate) fn coerce_boolean(&self, value: Value) -> bool {
        to_boolean_value(self, value)
    }

    pub(crate) fn coerce_primitive(
        &mut self,
        value: Value,
        hint: Hint,
    ) -> Result<Value, RuntimeError> {
        to_primitive_value(self, value, hint)
    }

    pub(crate) fn coerce_number(&mut self, value: Value) -> Result<f64, RuntimeError> {
        to_number_value(self, value)
    }

    pub(crate) fn coerce_string(&mut self, value: Value) -> Result<Value, RuntimeError> {
        to_string_value(self, value)
    }

    pub(crate) fn coerce_property_key(&mut self, value: Value) -> Result<Value, RuntimeError> {
        to_property_key_value(self, value)
    }

    pub(crate) fn typeof_value(&mut self, value: Value) -> Result<Value, RuntimeError> {
        typeof_value(self, value)
    }

    /// Junta os elementos de um array com `,` (usado por `ToString` de array).
    pub(crate) fn array_join(&mut self, array: Value) -> Result<Vec<u16>, RuntimeError> {
        self.join_array_units(array)
    }
}
