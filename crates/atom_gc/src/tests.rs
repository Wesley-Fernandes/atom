//! Testes de heap, handles e GC mark-sweep.

use atom_value::{CellId, Value};

use crate::{CellData, CellKind, GcError, Heap, Relocator, RootSet, Tracer, write_ref};

#[derive(Debug)]
enum TestCell {
    Leaf,
    Refs(Vec<u32>),
    ValueRef(Value),
}

impl CellData for TestCell {
    fn kind(&self) -> CellKind {
        CellKind::Host
    }

    fn trace(&self, tracer: &mut Tracer) {
        match self {
            Self::Leaf => {}
            Self::Refs(ids) => {
                for &id in ids {
                    if let Some(cell) = atom_value::CellId::new(id) {
                        tracer.mark(cell);
                    }
                }
            }
            Self::ValueRef(value) => tracer.mark_value(*value),
        }
    }

    fn update_refs(&mut self, relocator: &Relocator) {
        match self {
            Self::Leaf => {}
            Self::Refs(ids) => {
                for id in ids {
                    if let Some(cell) = CellId::new(*id) {
                        *id = relocator.resolve(cell).get();
                    }
                }
            }
            Self::ValueRef(value) => *value = relocator.resolve_value(*value),
        }
    }
}

fn cell_of(value: Value) -> atom_value::CellId {
    value.as_cell().expect("Value de célula")
}

#[test]
fn allocates_reads_and_exposes_cell_header() {
    let mut heap: Heap<TestCell> = Heap::new();
    let value = heap.alloc(TestCell::Leaf).expect("alocar");
    let id = cell_of(value);
    assert_ne!(id.get(), 0);
    assert!(heap.is_alive(id));
    assert_eq!(heap.live_count(), 1);
    assert_eq!(heap.allocations(), 1);
    let cell = heap.get(id).expect("célula viva");
    assert_eq!(cell.kind(), CellKind::Host);
    assert_eq!(cell.flags(), 0);
    assert!(!cell.marked());
    assert!(matches!(cell.data(), TestCell::Leaf));
    assert_eq!(format!("{value:?}"), "cell(1)");
    assert!(heap.get(id).is_some());
}

#[test]
fn heap_reads_stress_flag_from_environment() {
    let expected = std::env::var("ATOM_GC_STRESS")
        .map(|value| value == "1")
        .unwrap_or(false);
    let heap: Heap<TestCell> = Heap::new();
    assert_eq!(heap.stress(), expected);
}

#[test]
fn allocates_millions_of_cells() {
    let target = if cfg!(miri) { 1_000 } else { 1_000_000 };
    // Sem coleta automática, para medir a tabela cheia de células vivas.
    let mut heap: Heap<TestCell> = Heap::with_stress(false);
    heap.set_auto_collect(false);
    let mut first = None;
    let mut last = None;
    for index in 0..target {
        let value = heap.alloc(TestCell::Leaf).expect("alocar célula");
        let id = cell_of(value);
        assert_eq!(id.get() as usize, index + 1);
        if first.is_none() {
            first = Some(id);
        }
        last = Some(id);
    }
    assert_eq!(heap.live_count(), target);
    assert_eq!(heap.allocations() as usize, target);
    assert_eq!(first.expect("primeira").get(), 1);
    assert_eq!(last.expect("última").get() as usize, target);
    assert_eq!(heap.slot_count(), target);
}

#[test]
fn handles_keep_values_alive_and_scope_drop_releases_roots() {
    let mut heap: Heap<TestCell> = Heap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let kept = heap.alloc(TestCell::Leaf).expect("alocar");
    let handle = scope.handle(kept);
    assert_eq!(scope.len(), 1);
    assert!(!scope.is_empty());
    let dropped = heap.alloc(TestCell::Leaf).expect("alocar");
    let dropped_id = cell_of(dropped);
    assert_eq!(heap.live_count(), 2);

    let stats = heap.collect();
    assert_eq!(stats.live, 1);
    assert_eq!(stats.freed, 1);
    assert!(!heap.is_alive(dropped_id));
    assert!(heap.is_alive(cell_of(handle.get())));
    assert_eq!(handle.get(), kept);

    drop(scope);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 1);
    assert!(!heap.is_alive(cell_of(kept)));
    assert!(heap.collections() >= 2);
}

#[test]
fn root_guard_pins_and_releases_values() {
    let mut heap: Heap<TestCell> = Heap::new();
    let value = heap.alloc(TestCell::Leaf).expect("alocar");
    let id = cell_of(value);
    let roots = heap.roots();
    let guard = roots.pin(value);
    assert_eq!(roots.pinned_count(), 1);
    assert_eq!(guard.value(), value);
    assert_eq!(heap.collect().live, 1);
    assert!(heap.is_alive(id));
    drop(guard);
    assert_eq!(roots.pinned_count(), 0);
    assert_eq!(heap.collect().freed, 1);
    assert!(!heap.is_alive(id));
}

#[test]
fn gc_marks_graph_from_root_and_frees_unreachable_cycle() {
    let mut heap: Heap<TestCell> = Heap::new();
    let roots = heap.roots();
    let graph_scope = roots.handle_scope();

    let b = cell_of(heap.alloc(TestCell::Leaf).expect("alocar B"));
    let _b_handle = graph_scope.handle(Value::from_cell(b));
    let a = cell_of(heap.alloc(TestCell::Refs(vec![b.get()])).expect("alocar A"));
    let _a_handle = graph_scope.handle(Value::from_cell(a));

    let cycle_scope = roots.handle_scope();
    let c = cell_of(heap.alloc(TestCell::Leaf).expect("alocar C"));
    let _c_handle = cycle_scope.handle(Value::from_cell(c));
    let d = cell_of(heap.alloc(TestCell::Leaf).expect("alocar D"));
    let _d_handle = cycle_scope.handle(Value::from_cell(d));
    let c_cycle = cell_of(
        heap.alloc(TestCell::Refs(vec![d.get()]))
            .expect("alocar C'"),
    );
    let _c_cycle_handle = cycle_scope.handle(Value::from_cell(c_cycle));
    let d_cycle = cell_of(
        heap.alloc(TestCell::Refs(vec![c_cycle.get()]))
            .expect("alocar D'"),
    );
    let _d_cycle_handle = cycle_scope.handle(Value::from_cell(d_cycle));

    drop(cycle_scope);
    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert_eq!(stats.freed, 4);
    assert!(heap.is_alive(a));
    assert!(heap.is_alive(b));
    assert!(!heap.is_alive(c));
    assert!(!heap.is_alive(d));
    assert!(!heap.is_alive(c_cycle));
    assert!(!heap.is_alive(d_cycle));
    assert_eq!(heap.free_count(), 4);

    let reused = cell_of(heap.alloc(TestCell::Leaf).expect("reutilizar"));
    assert_eq!(reused, d_cycle);
    assert_eq!(heap.live_count(), 3);
}

#[test]
fn stress_collects_before_each_allocation() {
    let mut heap: Heap<TestCell> = Heap::with_stress(true);
    assert!(heap.stress());
    let roots = heap.roots();
    let scope = roots.handle_scope();

    let kept = heap.alloc(TestCell::Leaf).expect("alocar enraizado");
    let _handle = scope.handle(kept);
    let unrooted = heap.alloc(TestCell::Leaf).expect("alocar solto");
    let unrooted_id = cell_of(unrooted);
    // A próxima alocação coleta antes de alocar, libera o valor solto e
    // reutiliza o índice dele na terceira alocação.
    let third = heap.alloc(TestCell::Leaf).expect("terceira alocação");
    assert_eq!(heap.collections(), 3);
    assert_eq!(cell_of(third), unrooted_id);
    assert!(heap.is_alive(cell_of(kept)));
    assert_eq!(heap.live_count(), 2);

    let len = scope.handle(third);
    assert_eq!(len.get(), third);
    let mut heap_without_stress: Heap<TestCell> = Heap::with_stress(false);
    heap_without_stress.set_stress(true);
    assert!(heap_without_stress.stress());
    heap_without_stress.set_stress(false);
    assert!(!heap_without_stress.stress());
}

#[test]
fn nested_scopes_release_only_their_own_handles() {
    let mut heap: Heap<TestCell> = Heap::new();
    let roots = heap.roots();
    let outer = roots.handle_scope();
    let outer_value = heap.alloc(TestCell::Leaf).expect("alocar externo");
    let _outer_handle = outer.handle(outer_value);

    let inner = roots.handle_scope();
    let inner_value = heap.alloc(TestCell::Leaf).expect("alocar interno");
    let inner_handle = inner.handle(inner_value);
    let inner_id = cell_of(inner_handle.get());
    assert_eq!(heap.live_count(), 2);

    drop(inner);
    let stats = heap.collect();
    assert_eq!(stats.live, 1);
    assert_eq!(stats.freed, 1);
    assert!(!heap.is_alive(inner_id));
    assert!(heap.is_alive(cell_of(outer_value)));
    drop(outer);
}

#[test]
fn limit_returns_oom_and_collection_frees_capacity() {
    let mut heap: Heap<TestCell> = Heap::with_stress(false);
    heap.set_limit(Some(2));
    assert_eq!(heap.limit(), Some(2));
    let first = heap.alloc(TestCell::Leaf).expect("primeira");
    let second = heap.alloc(TestCell::Leaf).expect("segunda");
    assert_eq!(heap.alloc(TestCell::Leaf), Err(GcError::OutOfMemory));
    assert_eq!(GcError::OutOfMemory.to_string(), "memória do heap esgotada");
    assert_eq!(heap.live_count(), 2);

    let roots = heap.roots();
    let scope = roots.handle_scope();
    let _handle = scope.handle(first);
    // `second` não está enraizado; a coleta libera um slot.
    let stats = heap.collect();
    assert_eq!(stats.live, 1);
    assert_eq!(stats.freed, 1);
    let third = heap.alloc(TestCell::Leaf).expect("após coleta");
    assert_eq!(cell_of(third), cell_of(second));
    assert!(heap.is_alive(cell_of(first)));
}

#[test]
fn write_ref_updates_value_fields() {
    let mut heap: Heap<TestCell> = Heap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let value = heap
        .alloc(TestCell::ValueRef(Value::UNDEFINED))
        .expect("alocar");
    let _value_handle = scope.handle(value);
    let id = cell_of(value);
    let target = heap.alloc(TestCell::Leaf).expect("alocar alvo");
    let _target_handle = scope.handle(target);

    let cell = heap.get_mut(id).expect("célula viva");
    if let TestCell::ValueRef(slot) = cell.data_mut() {
        write_ref(slot, target);
        assert_eq!(*slot, target);
    } else {
        panic!("payload esperado ValueRef");
    }
    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert!(!heap.get(id).expect("célula").marked());
}

#[test]
fn rooted_array_keeps_slots_alive_until_drop_and_updates_values() {
    let mut heap: Heap<TestCell> = Heap::new();
    let roots = heap.roots();
    let array = roots.rooted_array(2, Value::UNDEFINED);
    assert_eq!(array.len(), 2);
    assert!(!array.is_empty());
    assert_eq!(array.get(0), Some(Value::UNDEFINED));
    assert!(!array.set(2, Value::TRUE));

    let first = heap.alloc(TestCell::Leaf).expect("alocar primeiro");
    assert!(array.set(0, first));
    let second = heap.alloc(TestCell::Leaf).expect("alocar segundo");
    assert!(array.set(1, second));
    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert_eq!(stats.freed, 0);

    let third = heap.alloc(TestCell::Leaf).expect("alocar terceiro");
    assert!(array.set(1, third));
    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert_eq!(stats.freed, 1);
    assert!(heap.is_alive(cell_of(first)));
    assert!(heap.is_alive(cell_of(third)));

    array.fill(Value::UNDEFINED);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 2);
    assert!(!heap.is_alive(cell_of(first)));
    drop(array);
    assert!(!heap.is_alive(cell_of(third)));
}

#[test]
fn with_roots_shares_an_existing_root_set() {
    let roots = RootSet::new();
    let mut heap: Heap<TestCell> = Heap::with_roots_and_stress(roots.clone(), false);
    let value = heap.alloc(TestCell::Leaf).expect("alocar");
    let guard = roots.pin(value);
    let stats = heap.collect();
    assert_eq!(stats.live, 1);
    assert_eq!(stats.freed, 0);
    drop(guard);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 1);
}

#[test]
fn moving_mode_relocates_on_every_allocation_and_updates_roots() {
    let mut heap: Heap<TestCell> = Heap::with_stress(false);
    heap.set_auto_collect(false);
    heap.set_moving(true);
    assert!(heap.moving());
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let slots = roots.slot_array(1, Value::UNDEFINED);
    let array = roots.rooted_array(1, Value::UNDEFINED);

    let target = heap.alloc(TestCell::Leaf).expect("alvo");
    let target_handle = scope.handle(target);
    let holder = heap.alloc(TestCell::ValueRef(Value::UNDEFINED)).expect("portador");
    let holder_guard = roots.pin(holder);
    let live_target = target_handle.get();
    assert!(slots.set(0, live_target));
    assert!(array.set(0, live_target));
    if let TestCell::ValueRef(value) = heap
        .get_mut(cell_of(holder_guard.value()))
        .expect("portador vivo")
        .data_mut()
    {
        write_ref(value, live_target);
    }
    let target_before = slots.get(0).expect("slot antes");
    let holder_before = holder_guard.value();

    let next = heap.alloc(TestCell::Leaf).expect("força realocação");
    let _next_guard = roots.pin(next);

    let moved_holder = holder_guard.value();
    let moved_target = slots.get(0).expect("slot");
    assert_ne!(moved_holder, holder_before, "realocação deve trocar o id");
    assert_ne!(moved_target, target_before, "realocação deve trocar o id do alvo");
    assert_eq!(target_handle.get(), moved_target);
    assert_eq!(array.get(0), Some(moved_target));
    assert_eq!(heap.live_count(), 3);
    assert!(heap.is_alive(cell_of(moved_holder)));
    assert!(heap.is_alive(cell_of(moved_target)));

    let cell = heap.get(cell_of(moved_holder)).expect("portador vivo");
    match cell.data() {
        TestCell::ValueRef(value) => assert_eq!(*value, moved_target),
        other => panic!("esperado ValueRef, veio {other:?}"),
    }
    let stats = heap.collect();
    assert_eq!(stats.live, 3);
    assert_eq!(stats.freed, 0);
}

#[test]
fn trace_follows_value_references() {
    let mut heap: Heap<TestCell> = Heap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let target = heap.alloc(TestCell::Leaf).expect("alvo");
    let _target_handle = scope.handle(target);
    let holder = heap.alloc(TestCell::ValueRef(target)).expect("portador");
    let _holder_handle = scope.handle(holder);
    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert!(heap.is_alive(cell_of(target)));
    assert!(heap.is_alive(cell_of(holder)));
}

#[test]
fn opt04_generational_minor_collection_with_write_barrier() {
    let mut heap = Heap::with_stress(false);
    let old_obj = heap.alloc(TestCell::ValueRef(Value::UNDEFINED)).unwrap();
    let _old_guard = heap.roots().pin(old_obj);
    // Promove `old_obj` para geração antiga
    let stats1 = heap.collect_minor();
    assert_eq!(stats1.live, 1);

    // Aloca objeto jovem alcançável apenas através do objeto antigo via write_barrier
    let young_kept = heap.alloc(TestCell::Leaf).unwrap();
    let _young_dead = heap.alloc(TestCell::Leaf).unwrap();
    let old_id = old_obj.as_cell().unwrap();
    if let Some(cell) = heap.get_mut(old_id) {
        if let TestCell::ValueRef(slot) = cell.data_mut() {
            write_ref(slot, young_kept);
        }
    }
    heap.write_barrier(old_id, young_kept);

    let stats2 = heap.collect_minor();
    assert_eq!(stats2.live, 2);
    assert_eq!(stats2.freed, 1);
    assert!(heap.is_alive(young_kept.as_cell().unwrap()));
}
