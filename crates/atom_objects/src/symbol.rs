use atom_gc::{Relocator, Tracer};
use atom_value::Value;

/// Representação de `Symbol` no heap.
#[derive(Debug, Clone)]
pub struct SymbolData {
    /// Descrição opcional (`Value::UNDEFINED` ou célula de string).
    pub description: Value,
    /// Identificador único deste símbolo (para comparação e chaves).
    pub id: u64,
    /// Indica se o símbolo foi registrado em `Symbol.for`.
    pub registered: bool,
}

impl SymbolData {
    pub fn new(id: u64, description: Value, registered: bool) -> Self {
        Self {
            description,
            id,
            registered,
        }
    }

    pub fn trace(&self, tracer: &mut Tracer) {
        tracer.mark_value(self.description);
    }

    pub(crate) fn update_refs(&mut self, relocator: &Relocator) {
        self.description = relocator.resolve_value(self.description);
    }
}
