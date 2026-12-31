use std::fmt;

use atom_value::{CellId, Value};

use crate::cell::{Cell, CellData, FLAG_OLD, FLAG_REMEMBERED, Relocator, Tracer};
use crate::roots::RootSet;

/// Piso de células vivas para a coleta automática (amortiza o custo do mark-sweep).
const MIN_AUTO_COLLECT_LIVE: usize = 16_384;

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
    remembered: Vec<CellId>,
    roots: RootSet,
    stress: bool,
    moving: bool,
    auto_collect: bool,
    next_collect: usize,
    limit: Option<usize>,
    live: usize,
    allocations: u64,
    collections: u64,
    minor_collections: u64,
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
            remembered: Vec::new(),
            roots,
            stress,
            moving: std::env::var("ATOM_GC_MOVE")
                .map(|value| value == "1")
                .unwrap_or(false),
            auto_collect: true,
            next_collect: MIN_AUTO_COLLECT_LIVE,
            limit: None,
            live: 0,
            allocations: 0,
            collections: 0,
            minor_collections: 0,
        }
    }

    /// Barreira de escrita geracional (OPT-04): registra `holder` no remembered set
    /// quando um objeto antigo passa a referenciar um valor jovem.
    pub fn write_barrier(&mut self, holder: CellId, new_value: Value) {
        let Some(target) = new_value.as_cell() else {
            return;
        };
        let target_is_young = self
            .get(target)
            .is_some_and(|c| (c.flags() & FLAG_OLD) == 0);
        if !target_is_young {
            return;
        }
        if let Some(cell) = self.get_mut(holder) {
            let flags = cell.flags();
            if (flags & FLAG_OLD) != 0 && (flags & FLAG_REMEMBERED) == 0 {
                cell.set_flags(flags | FLAG_REMEMBERED);
                self.remembered.push(holder);
            }
        }
    }

    /// Coleta menor geracional (OPT-04): coleta apenas a geração jovem, promovendo
    /// sobreviventes para `FLAG_OLD`.
    pub fn collect_minor(&mut self) -> CollectionStats {
        let roots = self.roots.values();
        let mut tracer = Tracer::new();
        for root in roots {
            tracer.mark_value(root);
        }
        for &rem_id in &self.remembered {
            if let Some(cell) = self.get(rem_id) {
                cell.data().trace(&mut tracer);
            }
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
                if (cell.flags() & FLAG_OLD) != 0 {
                    seen[index] = true;
                    continue;
                }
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

        let mut live = 0;
        let mut freed = 0;
        for (index, slot) in self.slots.iter_mut().enumerate().skip(1) {
            if let Some(cell) = slot {
                let is_old = (cell.flags() & FLAG_OLD) != 0;
                if is_old || seen[index] {
                    cell.set_flags((cell.flags() | FLAG_OLD) & !FLAG_REMEMBERED);
                    live += 1;
                } else {
                    *slot = None;
                    freed += 1;
                    self.free.push(index as u32);
                }
            }
        }
        self.remembered.clear();
        self.live = live;
        self.next_collect = self.live.saturating_mul(2).max(MIN_AUTO_COLLECT_LIVE);
        self.minor_collections += 1;
        CollectionStats { live, freed }
    }

    pub fn minor_collections(&self) -> u64 {
        self.minor_collections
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

    /// Liga ou desliga a realocação de todas as células vivas a cada alocação
    /// (modo de teste de raízes precisas, `ATOM_GC_MOVE=1`).
    pub fn set_moving(&mut self, enabled: bool) {
        self.moving = enabled;
    }

    /// Retorna `true` se o modo de realocação está ligado.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Realoca todas as células vivas para novos índices e reescreve raízes e
    /// referências internas com o mapa de realocação.
    fn relocate_all(&mut self, origin: CellId) -> CellId {
        if self.live == 0 {
            return origin;
        }
        let old_slots = std::mem::take(&mut self.slots);
        let old_len = old_slots.len();
        let mut cells: Vec<(u32, Cell<P>)> = Vec::with_capacity(self.live);
        for (index, slot) in old_slots.into_iter().enumerate().skip(1) {
            if let Some(cell) = slot {
                cells.push((index as u32, cell));
            }
        }
        let count = cells.len();
        if count == 0 {
            self.slots = vec![None];
            return origin;
        }
        let new_len = count + 2;
        let mut used = vec![false; new_len];
        let mut map = vec![0u32; old_len];
        let mut new_ids = Vec::with_capacity(count);
        for (old_id, _) in &cells {
            let mut chosen = None;
            for candidate in 1..new_len as u32 {
                if !used[candidate as usize] && candidate != *old_id {
                    chosen = Some(candidate);
                    break;
                }
            }
            let new_id = chosen.expect("índice livre para realocar");
            used[new_id as usize] = true;
            new_ids.push(new_id);
            let old_index = *old_id as usize;
            if old_index >= map.len() {
                map.resize(old_index + 1, 0);
            }
            map[old_index] = new_id;
        }
        let relocator = Relocator::new(map);
        let mut new_slots: Vec<Option<Cell<P>>> = (0..new_len).map(|_| None).collect();
        for ((_, mut cell), new_id) in cells.into_iter().zip(new_ids.iter().copied()) {
            cell.data_mut().update_refs(&relocator);
            new_slots[new_id as usize] = Some(cell);
        }
        self.roots.rewrite_values(&relocator);
        let remembered = std::mem::take(&mut self.remembered);
        self.remembered = remembered
            .into_iter()
            .map(|id| relocator.resolve(id))
            .collect();
        self.free = (1..new_len as u32)
            .filter(|&index| !used[index as usize])
            .collect();
        self.slots = new_slots;
        relocator.resolve(origin)
    }

    /// Liga ou desliga a coleta automática por crescimento do heap.
    pub fn set_auto_collect(&mut self, enabled: bool) {
        self.auto_collect = enabled;
    }

    /// Retorna `true` se a coleta automática está ligada.
    pub fn auto_collect(&self) -> bool {
        self.auto_collect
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
        if self.stress || (self.auto_collect && self.live >= self.next_collect) {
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
        if self.moving {
            let moved = self.relocate_all(id);
            return Ok(Value::from_cell(moved));
        }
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
                    cell.set_flags((cell.flags() | FLAG_OLD) & !FLAG_REMEMBERED);
                    live += 1;
                } else {
                    *slot = None;
                    freed += 1;
                    self.free.push(index as u32);
                }
            }
        }
        self.remembered.clear();
        self.live = live;
        self.next_collect = self.live.saturating_mul(2).max(MIN_AUTO_COLLECT_LIVE);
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

    /// Acessa direto o payload de uma célula viva (API única para o caminho
    /// quente de objetos, arrays e strings).
    #[inline]
    pub fn data(&self, id: CellId) -> Option<&P> {
        self.slots.get(id.get() as usize)?.as_ref().map(Cell::data)
    }

    /// Acessa direto o payload de uma célula viva para escrita.
    #[inline]
    pub fn data_mut(&mut self, id: CellId) -> Option<&mut P> {
        self.slots
            .get_mut(id.get() as usize)?
            .as_mut()
            .map(Cell::data_mut)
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
