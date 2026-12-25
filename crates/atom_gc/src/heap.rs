use std::fmt;

use atom_value::{CellId, Value};

use crate::cell::{Cell, CellData, Tracer};
use crate::roots::RootSet;

/// Erro de alocação do heap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GcError {
    /// Limite de células vivas atingido (ou espaço de `CellId` esgotado).
    OutOfMemory,
}

impl fmt::Display for GcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfMemory => f.write_str("memória do heap esgotada"),
        }
    }
}

impl std::error::Error for GcError {}

/// Resultado de uma coleta completa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CollectionStats {
    /// Células que sobreviveram à coleta.
    pub live: usize,
    /// Células liberadas para a free list.
    pub freed: usize,
}

/// Heap de células indexado por `CellId` (ADR 0002).
///
/// O índice 0 nunca é usado; `CellId` é sempre maior que zero. A free list
/// reutiliza índices de células liberadas, mantendo a identidade lógica
/// separada do endereço físico.
pub struct Heap<P: CellData> {
    slots: Vec<Option<Cell<P>>>,
    free: Vec<u32>,
    roots: RootSet,
    stress: bool,
    limit: Option<usize>,
    live: usize,
    allocations: u64,
    collections: u64,
}

impl<P: CellData> Heap<P> {
    /// Cria um heap vazio. O modo stress é lido de `ATOM_GC_STRESS=1`.
    pub fn new() -> Self {
        let stress = std::env::var("ATOM_GC_STRESS")
            .map(|value| value == "1")
            .unwrap_or(false);
        Self::with_stress(stress)
    }

    /// Cria um heap vazio com o modo stress escolhido explicitamente.
    pub fn with_stress(stress: bool) -> Self {
        Self::with_roots_and_stress(RootSet::new(), stress)
    }

    /// Cria um heap vazio compartilhando um conjunto de raízes existente.
    ///
    /// O modo stress continua sendo lido de `ATOM_GC_STRESS=1`. Útil para o
    /// interpretador, que enraíza frames e heap no mesmo `RootSet`.
    pub fn with_roots(roots: RootSet) -> Self {
        let stress = std::env::var("ATOM_GC_STRESS")
            .map(|value| value == "1")
            .unwrap_or(false);
        Self::with_roots_and_stress(roots, stress)
    }

    /// Cria um heap vazio com raízes e modo stress explícitos.
    pub fn with_roots_and_stress(roots: RootSet, stress: bool) -> Self {
        Self {
            slots: vec![None],
            free: Vec::new(),
            roots,
            stress,
            limit: None,
            live: 0,
            allocations: 0,
            collections: 0,
        }
    }

    /// Conjunto de raízes compartilhado com este heap.
    pub fn roots(&self) -> RootSet {
        self.roots.clone()
    }

    /// Liga ou desliga a coleta completa antes de cada alocação.
    pub fn set_stress(&mut self, enabled: bool) {
        self.stress = enabled;
    }

    /// Retorna `true` se o modo stress está ligado.
    pub fn stress(&self) -> bool {
        self.stress
    }

    /// Define um limite de células vivas; `None` remove o limite.
    pub fn set_limit(&mut self, limit: Option<usize>) {
        self.limit = limit;
    }

    /// Limite atual de células vivas.
    pub fn limit(&self) -> Option<usize> {
        self.limit
    }

    /// Aloca uma célula com o payload dado e devolve o `Value` de célula.
    ///
    /// Com `ATOM_GC_STRESS=1` (ou `set_stress(true)`), uma coleta completa
    /// acontece antes da alocação. O valor retornado só sobrevive à próxima
    /// alocação se estiver em um handle, `RootGuard` ou outro slot alcançável.
    pub fn alloc(&mut self, data: P) -> Result<Value, GcError> {
        if self.stress {
            self.collect();
        }
        if let Some(limit) = self.limit {
            if self.live >= limit {
                return Err(GcError::OutOfMemory);
            }
        }
        let kind = data.kind();
        let cell = Cell::new(kind, data);
        let index = if let Some(index) = self.free.pop() {
            let index_usize = index as usize;
            self.slots[index_usize] = Some(cell);
            index
        } else {
            let index = u32::try_from(self.slots.len()).map_err(|_| GcError::OutOfMemory)?;
            self.slots.push(Some(cell));
            index
        };
        self.live += 1;
        self.allocations += 1;
        let id = CellId::new(index).expect("índice de célula é sempre maior que zero");
        Ok(Value::from_cell(id))
    }

    /// Executa uma coleta mark-sweep completa usando as raízes atuais.
    ///
    /// A marcação percorre referências com worklist explícita (sem recursão).
    /// Células não marcadas são descartadas e seus índices entram na free list.
    pub fn collect(&mut self) -> CollectionStats {
        let roots = self.roots.values();
        let mut tracer = Tracer::new();
        for root in roots {
            tracer.mark_value(root);
        }
        let mut seen = vec![false; self.slots.len()];
        let mut ephemerons: Vec<(CellId, Value)> = Vec::new();
        loop {
            while let Some(id) = tracer.pop() {
                let index = id.get() as usize;
                if index >= self.slots.len() || seen[index] {
                    continue;
                }
                let Some(cell) = self.slots[index].as_ref() else {
                    continue;
                };
                seen[index] = true;
                cell.data().trace(&mut tracer);
                cell.data().trace_ephemerons(&mut ephemerons);
            }
            let mut progressed = false;
            for &(key_id, val) in &ephemerons {
                let key_idx = key_id.get() as usize;
                if key_idx < seen.len() && seen[key_idx] {
                    if let Some(val_id) = val.as_cell() {
                        let val_idx = val_id.get() as usize;
                        if val_idx < seen.len() && !seen[val_idx] {
                            tracer.mark(val_id);
                            progressed = true;
                        }
                    }
                }
            }
            if !progressed {
                break;
            }
        }

        let is_alive = |id: CellId| -> bool {
            let idx = id.get() as usize;
            idx < seen.len() && seen[idx]
        };
        for (index, slot) in self.slots.iter_mut().enumerate().skip(1) {
            if seen[index] {
                if let Some(cell) = slot {
                    cell.data_mut().sweep_weak(&is_alive);
                }
            }
        }

        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(cell) = slot {
                cell.set_marked(seen[index]);
            }
        }

        let mut live = 0;
        let mut freed = 0;
        for (index, slot) in self.slots.iter_mut().enumerate().skip(1) {
            if let Some(cell) = slot {
                if cell.marked() {
                    cell.set_marked(false);
                    live += 1;
                } else {
                    *slot = None;
                    freed += 1;
                    self.free.push(index as u32);
                }
            }
        }
        self.live = live;
        self.collections += 1;
        CollectionStats { live, freed }
    }

    /// Acessa uma célula viva (somente leitura).
    pub fn get(&self, id: CellId) -> Option<&Cell<P>> {
        self.slots.get(id.get() as usize)?.as_ref()
    }

    /// Acessa uma célula viva para escrita.
    ///
    /// O empréstimo devolvido impede chamar `alloc` enquanto estiver vivo; se
    /// a operação precisar alocar, copie o payload antes ou use handles.
    pub fn get_mut(&mut self, id: CellId) -> Option<&mut Cell<P>> {
        self.slots.get_mut(id.get() as usize)?.as_mut()
    }

    /// Retorna `true` se o índice aponta para uma célula viva.
    pub fn is_alive(&self, id: CellId) -> bool {
        self.get(id).is_some()
    }

    /// Número de células vivas.
    pub fn live_count(&self) -> usize {
        self.live
    }

    /// Número de índices já reservados na tabela (exclui o índice 0).
    pub fn slot_count(&self) -> usize {
        self.slots.len().saturating_sub(1)
    }

    /// Número de índices na free list.
    pub fn free_count(&self) -> usize {
        self.free.len()
    }

    /// Total de alocações bem-sucedidas desde a criação do heap.
    pub fn allocations(&self) -> u64 {
        self.allocations
    }

    /// Total de coletas executadas desde a criação do heap.
    pub fn collections(&self) -> u64 {
        self.collections
    }
}

impl<P: CellData> Default for Heap<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: CellData> fmt::Debug for Heap<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Heap")
            .field("live", &self.live)
            .field("slots", &self.slots.len().saturating_sub(1))
            .field("free", &self.free.len())
            .field("stress", &self.stress)
            .finish()
    }
}
