use atom_value::{CellId, Value};

/// Tipo lógico de uma célula no heap (cabeçalho da célula).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CellKind {
    String,
    Symbol,
    BigInt,
    Object,
    Array,
    Function,
    Environment,
    /// Payload de teste ou de hospedeiro fora do motor.
    Host,
}

/// Conteúdo tipado de uma célula do heap.
///
/// `trace` deve chamar [`Tracer::mark`] ou [`Tracer::mark_value`] para cada
/// `CellId`/`Value` de célula guardado diretamente pelo payload.
pub trait CellData {
    /// Tipo lógico gravado no cabeçalho da célula no momento da alocação.
    fn kind(&self) -> CellKind;

    /// Visita as referências diretas para o marcador do GC.
    fn trace(&self, tracer: &mut Tracer);

    /// Reporta pares `(chave, valor)` de ephemerons (`WeakMap`) para marcação condicional.
    fn trace_ephemerons(&self, _out: &mut Vec<(CellId, Value)>) {}

    /// Atualiza referências fracas após a marcação, antes da varredura.
    fn sweep_weak(&mut self, _alive: &dyn Fn(CellId) -> bool) {}
}

/// Marcador de referências usado pelo GC durante a fase de marcação.
///
/// A worklist é explícita para não usar a pilha nativa e permitir heaps
/// grandes ou cíclicos sem risco de estouro de pilha.
pub struct Tracer {
    worklist: Vec<CellId>,
}

impl Tracer {
    pub(crate) fn new() -> Self {
        Self {
            worklist: Vec::new(),
        }
    }

    /// Agenda uma célula para marcação.
    pub fn mark(&mut self, cell: CellId) {
        self.worklist.push(cell);
    }

    /// Agenda a célula guardada em um `Value`, se houver.
    pub fn mark_value(&mut self, value: Value) {
        if let Some(cell) = value.as_cell() {
            self.mark(cell);
        }
    }

    pub(crate) fn pop(&mut self) -> Option<CellId> {
        self.worklist.pop()
    }
}

/// Flag de geração antiga (sobreviveu a uma coleta menor, OPT-04).
pub const FLAG_OLD: u8 = 0x01;
/// Flag indicando que a célula antiga já está no remembered set.
pub const FLAG_REMEMBERED: u8 = 0x02;

/// Célula do heap: cabeçalho (marca, tipo, flags) e payload tipado.
#[derive(Debug)]
pub struct Cell<P> {
    kind: CellKind,
    flags: u8,
    marked: bool,
    data: P,
}

impl<P> Cell<P> {
    pub(crate) fn new(kind: CellKind, data: P) -> Self {
        Self {
            kind,
            flags: 0,
            marked: false,
            data,
        }
    }

    /// Tipo lógico da célula.
    pub fn kind(&self) -> CellKind {
        self.kind
    }

    /// Flags reservadas do cabeçalho (ex.: futuras marcas geracionais).
    pub fn flags(&self) -> u8 {
        self.flags
    }

    /// Ajusta as flags do cabeçalho.
    pub fn set_flags(&mut self, flags: u8) {
        self.flags = flags;
    }

    /// Estado de marca observado durante a coleta; é falso fora da coleta.
    pub fn marked(&self) -> bool {
        self.marked
    }

    pub(crate) fn set_marked(&mut self, marked: bool) {
        self.marked = marked;
    }

    /// Payload tipado da célula.
    pub fn data(&self) -> &P {
        &self.data
    }

    /// Payload tipado mutável. O empréstimo não pode atravessar uma alocação
    /// no heap porque o compilador exige `&mut Heap`.
    pub fn data_mut(&mut self) -> &mut P {
        &mut self.data
    }
}

/// Escreve uma referência em um campo que guarda `Value`.
///
/// Todo campo de objeto/handle/array que guarda `Value` deve passar por aqui.
/// No mark-sweep stop-the-world atual a barreira ainda não tem custo
/// incremental; este ponto central existe para a futura barreira geracional
/// (OPT-04) e para verificações de depuração sem efeitos colaterais.
pub fn write_ref(slot: &mut Value, value: Value) {
    *slot = value;
}
