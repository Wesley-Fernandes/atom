use std::cell::Cell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use atom_bytecode::FunctionInfo;
use atom_objects::ShapeId;
use atom_value::CellId;

/// Inline cache de propriedade indexado por `(ShapeId, slot_offset)` (OPT-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropertyIc {
    #[default]
    Uninitialized,
    Monomorphic {
        shape: ShapeId,
        slot: usize,
    },
    Polymorphic {
        entries: [(ShapeId, usize); 4],
        len: u8,
    },
    Megamorphic,
}

impl PropertyIc {
    #[inline]
    pub fn lookup(&self, shape: ShapeId) -> Option<usize> {
        match self {
            Self::Monomorphic { shape: s, slot } if *s == shape => Some(*slot),
            Self::Polymorphic { entries, len } => {
                for &(s, slot) in &entries[..usize::from(*len)] {
                    if s == shape {
                        return Some(slot);
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub fn update(&mut self, shape: ShapeId, slot: usize) {
        match self {
            Self::Uninitialized => {
                *self = Self::Monomorphic { shape, slot };
            }
            Self::Monomorphic {
                shape: s0,
                slot: sl0,
            } => {
                if *s0 == shape {
                    *sl0 = slot;
                } else {
                    let mut entries = [(*s0, *sl0); 4];
                    entries[1] = (shape, slot);
                    *self = Self::Polymorphic { entries, len: 2 };
                }
            }
            Self::Polymorphic { entries, len } => {
                let n = usize::from(*len);
                for entry in &mut entries[..n] {
                    if entry.0 == shape {
                        entry.1 = slot;
                        return;
                    }
                }
                if n < 4 {
                    entries[n] = (shape, slot);
                    *len += 1;
                } else {
                    *self = Self::Megamorphic;
                }
            }
            Self::Megamorphic => {}
        }
    }
}

/// Inline cache de chamadas para funções monomórficas (OPT-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CallIc {
    #[default]
    Uninitialized,
    Monomorphic {
        callee: CellId,
        hits: u32,
    },
    Megamorphic,
}

impl CallIc {
    pub fn record(&mut self, callee: CellId) {
        match self {
            Self::Uninitialized => {
                *self = Self::Monomorphic { callee, hits: 1 };
            }
            Self::Monomorphic { callee: c, hits } => {
                if *c == callee {
                    *hits = hits.saturating_add(1);
                } else {
                    *self = Self::Megamorphic;
                }
            }
            Self::Megamorphic => {}
        }
    }
}

/// Cache de resolução de um nome global em uma instrução (T1.7).
///
/// Guarda a posição de dados encontrada no objeto global e a versão global em
/// que a resolução foi feita. Qualquer criação, remoção, acessor ou ligação
/// léxica que possa sombrear o nome incrementa a versão e invalida a entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalIc {
    pub version: u64,
    pub shape: ShapeId,
    pub slot: usize,
}

/// Vetor de feedback de uma função, indexado diretamente pelo `feedback_slot`.
#[derive(Debug, Default)]
pub struct FeedbackVector {
    prop_ics: Vec<PropertyIc>,
    global_ics: Vec<Option<GlobalIc>>,
    jit_global_ics: Vec<Option<GlobalIc>>,
}

impl FeedbackVector {
    pub fn new(len: usize) -> Self {
        Self {
            prop_ics: vec![PropertyIc::Uninitialized; len],
            global_ics: Vec::new(),
            jit_global_ics: Vec::new(),
        }
    }

    /// Lê o cache global da instrução no `pc`, se existir.
    #[inline]
    pub fn global_ic(&self, pc: u32) -> Option<GlobalIc> {
        self.global_ics.get(pc as usize).copied().flatten()
    }

    /// Atualiza o cache global da instrução no `pc`.
    pub fn update_global(&mut self, pc: u32, ic: GlobalIc) {
        let index = pc as usize;
        if index >= self.global_ics.len() {
            self.global_ics.resize(index + 1, None);
        }
        self.global_ics[index] = Some(ic);
    }

    /// Lê o cache global de uma instrução executada pelo JIT, indexado pelo
    /// índice da constante do nome.
    #[inline]
    pub fn jit_global_ic(&self, index: u32) -> Option<GlobalIc> {
        self.jit_global_ics.get(index as usize).copied().flatten()
    }

    /// Atualiza o cache global usado pelo JIT para o índice de nome.
    pub fn update_jit_global(&mut self, index: u32, ic: GlobalIc) {
        let index = index as usize;
        if index >= self.jit_global_ics.len() {
            self.jit_global_ics.resize(index + 1, None);
        }
        self.jit_global_ics[index] = Some(ic);
    }

    /// Lê o IC do slot, se dentro da faixa.
    #[inline]
    pub fn prop_ic(&self, slot: u16) -> Option<&PropertyIc> {
        self.prop_ics.get(usize::from(slot))
    }

    /// Atualiza o IC do slot, expandindo o vetor defensivamente se preciso.
    pub fn update_prop(&mut self, slot: u16, shape: ShapeId, offset: usize) {
        let index = usize::from(slot);
        if index >= self.prop_ics.len() {
            self.prop_ics.resize(index + 1, PropertyIc::Uninitialized);
        }
        self.prop_ics[index].update(shape, offset);
    }

    /// Todos os ICs de propriedade desta função.
    pub fn prop_ics(&self) -> &[PropertyIc] {
        &self.prop_ics
    }
}

#[derive(Debug)]
struct FunctionFeedback {
    function: Weak<FunctionInfo>,
    vector: FeedbackVector,
}

/// Intervalo entre podas periódicas de funções mortas.
const PRUNE_INTERVAL: u32 = 1024;

/// Tabela de ICs por função, com vetor de feedback indexado por slot.
#[derive(Debug)]
pub struct IcTable {
    functions: Vec<FunctionFeedback>,
    by_function: HashMap<usize, usize>,
    /// Último par `(ponteiro da função, índice do vetor)` para evitar hash em
    /// acessos repetidos dentro do mesmo frame.
    last_function: Cell<(usize, usize)>,
    pub call_ics: HashMap<(u64, u16), CallIc>,
    pub prop_hits: u64,
    pub prop_misses: u64,
    pub global_hits: u64,
    pub global_misses: u64,
    updates_since_prune: u32,
}

impl Default for IcTable {
    fn default() -> Self {
        Self::new()
    }
}

impl IcTable {
    pub fn new() -> Self {
        Self {
            functions: Vec::new(),
            by_function: HashMap::new(),
            last_function: Cell::new((0, 0)),
            call_ics: HashMap::new(),
            prop_hits: 0,
            prop_misses: 0,
            global_hits: 0,
            global_misses: 0,
            updates_since_prune: 0,
        }
    }

    #[inline]
    fn index_for(&self, fn_id: u64) -> Option<usize> {
        let ptr = fn_id as usize;
        let (cached_ptr, cached_index) = self.last_function.get();
        if cached_ptr == ptr
            && let Some(feedback) = self.functions.get(cached_index)
            && feedback.function.strong_count() > 0
        {
            return Some(cached_index);
        }
        let index = *self.by_function.get(&ptr)?;
        let feedback = self.functions.get(index)?;
        // Um endereço pode ser reutilizado por outra `FunctionInfo` depois que
        // a anterior morre; entrada morta não pode contaminar o novo função.
        if feedback.function.strong_count() == 0 {
            return None;
        }
        self.last_function.set((ptr, index));
        Some(index)
    }

    /// Lê o IC de um slot de função, se a função já tiver feedback.
    #[inline]
    pub fn get_prop_ic(&self, fn_id: u64, slot: u16) -> Option<&PropertyIc> {
        let index = self.index_for(fn_id)?;
        self.functions.get(index)?.vector.prop_ic(slot)
    }

    /// Procura o slot de propriedade em cache para `shape`.
    #[inline]
    pub fn lookup_prop(&self, fn_id: u64, slot: u16, shape: ShapeId) -> Option<usize> {
        let index = self.index_for(fn_id)?;
        self.functions
            .get(index)?
            .vector
            .prop_ic(slot)?
            .lookup(shape)
    }

    /// Atualiza o IC de propriedade do slot. A poda de funções mortas é feita
    /// periodicamente (e no GC), não em cada aquecimento de IC.
    fn feedback_index_for(&mut self, function: &Rc<FunctionInfo>) -> usize {
        let ptr = Rc::as_ptr(function) as usize;
        let index = if let Some(&index) = self.by_function.get(&ptr) {
            if self.functions[index].function.strong_count() == 0 {
                self.functions[index] = FunctionFeedback {
                    function: Rc::downgrade(function),
                    vector: FeedbackVector::new(usize::from(function.feedback_count)),
                };
            }
            index
        } else {
            let index = self.functions.len();
            self.functions.push(FunctionFeedback {
                function: Rc::downgrade(function),
                vector: FeedbackVector::new(usize::from(function.feedback_count)),
            });
            self.by_function.insert(ptr, index);
            index
        };
        self.last_function.set((ptr, index));
        index
    }

    pub fn update_prop_ic(
        &mut self,
        function: &Rc<FunctionInfo>,
        slot: u16,
        shape: ShapeId,
        offset: usize,
    ) {
        let index = self.feedback_index_for(function);
        self.functions[index]
            .vector
            .update_prop(slot, shape, offset);
        // Poda apenas em ciclo periódico (e no GC), nunca a cada atualização.
        self.updates_since_prune = self.updates_since_prune.saturating_add(1);
        if self.updates_since_prune >= PRUNE_INTERVAL {
            self.prune_dead_functions();
        }
    }

    /// Remove vetores de funções que já não têm referência viva.
    #[inline]
    pub fn get_global_ic(&self, fn_id: u64, pc: u32) -> Option<GlobalIc> {
        let index = self.index_for(fn_id)?;
        self.functions.get(index)?.vector.global_ic(pc)
    }

    pub fn update_global_ic(&mut self, function: &Rc<FunctionInfo>, pc: u32, ic: GlobalIc) {
        let index = self.feedback_index_for(function);
        self.functions[index].vector.update_global(pc, ic);
    }

    #[inline]
    pub fn get_jit_global_ic(&self, fn_id: u64, name_index: u32) -> Option<GlobalIc> {
        let index = self.index_for(fn_id)?;
        self.functions.get(index)?.vector.jit_global_ic(name_index)
    }

    pub fn update_jit_global_ic(
        &mut self,
        function: &Rc<FunctionInfo>,
        name_index: u32,
        ic: GlobalIc,
    ) {
        let index = self.feedback_index_for(function);
        self.functions[index]
            .vector
            .update_jit_global(name_index, ic);
    }

    pub fn prune_dead_functions(&mut self) {
        self.updates_since_prune = 0;
        if !self
            .functions
            .iter()
            .any(|feedback| feedback.function.strong_count() == 0)
        {
            return;
        }
        let old = std::mem::take(&mut self.functions);
        self.by_function.clear();
        self.last_function.set((0, 0));
        let mut dead_ptrs = Vec::new();
        for feedback in old {
            if feedback.function.strong_count() == 0 {
                dead_ptrs.push(feedback.function.as_ptr() as usize);
                continue;
            }
            let ptr = feedback.function.as_ptr() as usize;
            let index = self.functions.len();
            self.functions.push(feedback);
            self.by_function.insert(ptr, index);
        }
        if !dead_ptrs.is_empty() {
            self.call_ics
                .retain(|(id, _), _| !dead_ptrs.contains(&(*id as usize)));
        }
    }

    /// Itera sobre todos os ICs de propriedade vivos (diagnóstico e testes).
    pub fn prop_ics(&self) -> impl Iterator<Item = &PropertyIc> {
        self.functions
            .iter()
            .flat_map(|feedback| feedback.vector.prop_ics.iter())
    }

    pub fn record_call(&mut self, fn_id: u64, slot: u16, callee: CellId) {
        self.call_ics
            .entry((fn_id, slot))
            .or_default()
            .record(callee);
    }
}
