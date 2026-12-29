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

/// Tabela de ICs por `(função_id, slot_de_feedback)`.
#[derive(Debug, Default)]
pub struct IcTable {
    pub prop_ics: HashMap<(u64, u16), PropertyIc>,
    pub call_ics: HashMap<(u64, u16), CallIc>,
    pub prop_hits: u64,
    pub prop_misses: u64,
    function_refs: HashMap<u64, Weak<FunctionInfo>>,
}

impl IcTable {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn get_prop_ic(&self, fn_id: u64, slot: u16) -> Option<&PropertyIc> {
        self.prop_ics.get(&(fn_id, slot))
    }

    pub fn update_prop_ic(
        &mut self,
        function: &Rc<FunctionInfo>,
        slot: u16,
        shape: ShapeId,
        offset: usize,
    ) {
        self.prune_dead_functions();
        let fn_id = Rc::as_ptr(function) as usize as u64;
        self.function_refs
            .entry(fn_id)
            .or_insert_with(|| Rc::downgrade(function));
        self.prop_ics
            .entry((fn_id, slot))
            .or_default()
            .update(shape, offset);
    }

    fn prune_dead_functions(&mut self) {
        let dead: std::collections::HashSet<u64> = self
            .function_refs
            .iter()
            .filter_map(|(&id, function)| (function.strong_count() == 0).then_some(id))
            .collect();
        if dead.is_empty() {
            return;
        }
        self.prop_ics.retain(|(id, _), _| !dead.contains(id));
        self.call_ics.retain(|(id, _), _| !dead.contains(id));
        self.function_refs.retain(|id, _| !dead.contains(id));
    }

    pub fn record_call(&mut self, fn_id: u64, slot: u16, callee: CellId) {
        self.call_ics
            .entry((fn_id, slot))
            .or_default()
            .record(callee);
    }
}
