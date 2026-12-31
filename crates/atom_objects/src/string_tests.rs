//! Testes de strings Latin-1/UTF-16, ropes e internamento.

use crate::{
    HeapCell, JsHeap, LinearStorage, LinearString, ObjectError, StringData, StringInterner,
    alloc_string, concat_strings, string_len, string_unit_at, string_units,
};

fn cell_of(value: atom_value::Value) -> atom_value::CellId {
    value.as_cell().expect("Value de célula")
}

fn string_data(heap: &JsHeap, value: atom_value::Value) -> &StringData {
    match heap.get(cell_of(value)).expect("célula viva").data() {
        HeapCell::String(data) => data,
        other => panic!("esperada string, veio {other:?}"),
    }
}

#[test]
fn latin1_and_utf16_storage_preserve_units_and_surrogates() {
    let mut heap = JsHeap::new();
    let latin = alloc_string(&mut heap, &[0x41, 0xE9, 0xFF]).expect("alocar latin1");
    assert_eq!(string_len(&heap, latin), Some(3));
    assert!(string_data(&heap, latin).is_latin1());
    assert!(!string_data(&heap, latin).is_rope());
    match string_data(&heap, latin) {
        StringData::Linear(linear) => {
            assert_eq!(linear.len(), 3);
            assert!(!linear.is_empty());
            assert_eq!(
                linear.storage(),
                &LinearStorage::Latin1(vec![0x41, 0xE9, 0xFF])
            );
        }
        other => panic!("esperada linear, veio {other:?}"),
    }
    assert_eq!(
        string_units(&heap, latin).expect("unidades"),
        vec![0x41, 0xE9, 0xFF]
    );

    // Surrogates isolados e unidade acima de 0xFF exigem UTF-16.
    let surrogate_units = [0x0041, 0x0100, 0xD800, 0x0042, 0xDFFF, 0xDC00];
    let utf16 = alloc_string(&mut heap, &surrogate_units).expect("alocar utf16");
    assert_eq!(string_len(&heap, utf16), Some(surrogate_units.len()));
    assert!(!string_data(&heap, utf16).is_latin1());
    match string_data(&heap, utf16) {
        StringData::Linear(linear) => {
            assert_eq!(
                linear.storage(),
                &LinearStorage::Utf16(surrogate_units.to_vec())
            );
        }
        other => panic!("esperada linear, veio {other:?}"),
    }
    assert_eq!(
        string_units(&heap, utf16).expect("unidades"),
        surrogate_units.to_vec()
    );

    let empty = alloc_string(&mut heap, &[]).expect("alocar vazia");
    assert_eq!(string_len(&heap, empty), Some(0));
    assert!(string_data(&heap, empty).is_empty());
    assert_eq!(
        string_units(&heap, empty).expect("unidades"),
        Vec::<u16>::new()
    );

    let direct = LinearString::from_units(&[0x0101, 0x0300]);
    assert_eq!(direct.len(), 2);
    assert!(matches!(dir_storage(&direct), LinearStorage::Utf16(_)));
    let data = StringData::from_units(&[0xD800]);
    assert_eq!(data.len(), 1);
    assert!(!data.is_latin1());
}

fn dir_storage(string: &LinearString) -> &LinearStorage {
    string.storage()
}

#[test]
fn concat_builds_rope_and_shortcuts_empty_strings() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();

    let left = alloc_string(&mut heap, &[0x61, 0x62]).expect("alocar esquerda");
    let _left_handle = scope.handle(left);
    let right = alloc_string(&mut heap, &[0x63, 0x64]).expect("alocar direita");
    let _right_handle = scope.handle(right);
    let rope = concat_strings(&mut heap, left, right).expect("concatenar");
    let _rope_handle = scope.handle(rope);

    assert_eq!(string_len(&heap, rope), Some(4));
    assert!(string_data(&heap, rope).is_rope());
    assert_eq!(
        string_data(&heap, rope),
        &StringData::Rope {
            left: cell_of(left),
            right: cell_of(right),
            length: 4,
        }
    );
    assert_eq!(
        string_units(&heap, rope).expect("achatar"),
        vec![0x61, 0x62, 0x63, 0x64]
    );

    let empty = alloc_string(&mut heap, &[]).expect("alocar vazia");
    let _empty_handle = scope.handle(empty);
    assert_eq!(concat_strings(&mut heap, empty, right), Ok(right));
    assert_eq!(concat_strings(&mut heap, left, empty), Ok(left));

    let not_string = atom_value::Value::UNDEFINED;
    assert_eq!(
        concat_strings(&mut heap, left, not_string),
        Err(ObjectError::NotString)
    );
    assert_eq!(
        concat_strings(&mut heap, not_string, right),
        Err(ObjectError::NotString)
    );
    assert_eq!(string_units(&heap, not_string), Err(ObjectError::NotString));
    assert_eq!(string_len(&heap, not_string), None);
}

#[test]
fn rope_keeps_children_alive_across_gc() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();

    let left = alloc_string(&mut heap, &[0x61]).expect("alocar esquerda");
    let left_guard = roots.pin(left);
    let right = alloc_string(&mut heap, &[0x62]).expect("alocar direita");
    let right_guard = roots.pin(right);
    let rope = concat_strings(&mut heap, left, right).expect("concatenar");
    let rope_handle = scope.handle(rope);
    drop(left_guard);
    drop(right_guard);

    let stats = heap.collect();
    assert_eq!(stats.live, 3);
    assert_eq!(stats.freed, 0);
    assert_eq!(
        string_units(&heap, rope_handle.get()).expect("achatar"),
        vec![0x61, 0x62]
    );
    assert!(heap.is_alive(cell_of(left)));
    assert!(heap.is_alive(cell_of(right)));

    drop(scope);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 3);
}

#[test]
fn deep_rope_flattens_without_native_stack_overflow() {
    // Sem stress para construir a corrente sem coleta a cada elo.
    let mut heap = JsHeap::with_stress(false);
    let depth = if cfg!(miri) { 200 } else { 5_000 };
    let mut current = alloc_string(&mut heap, &[0x61]).expect("base");
    let tail = alloc_string(&mut heap, &[0x62]).expect("cauda");
    for _ in 0..depth {
        current = concat_strings(&mut heap, current, tail).expect("elo");
    }
    let units = string_units(&heap, current).expect("achatar");
    assert_eq!(units.len(), depth + 1);
    assert_eq!(units[0], 0x61);
    assert!(units[1..].iter().all(|&unit| unit == 0x62));
    assert_eq!(string_len(&heap, current), Some(depth + 1));
}

#[test]
fn rope_indexing_reads_units_without_flattening() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let latin = alloc_string(&mut heap, &[0x61, 0xE9]).expect("latin1");
    let _latin = scope.handle(latin);
    let utf16 = alloc_string(&mut heap, &[0x0100, 0xD800]).expect("utf16");
    let _utf16 = scope.handle(utf16);
    let rope = concat_strings(&mut heap, latin, utf16).expect("rope");
    let deep = concat_strings(&mut heap, rope, latin).expect("rope fundo");
    let _deep = scope.handle(deep);

    let units = [0x61, 0xE9, 0x0100, 0xD800, 0x61, 0xE9];
    for (index, &expected) in units.iter().enumerate() {
        assert_eq!(string_unit_at(&heap, deep, index), Some(expected));
    }
    assert_eq!(string_unit_at(&heap, deep, units.len()), None);
    assert_eq!(string_unit_at(&heap, atom_value::Value::UNDEFINED, 0), None);
}

#[test]
fn rope_is_not_interned_until_requested_and_hashes_by_content() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let mut interner = StringInterner::new(&roots);
    let a = interner.intern_units(&mut heap, &[0x61]).expect("a");
    let b = interner.intern_units(&mut heap, &[0x62]).expect("b");
    let rope = concat_strings(&mut heap, a, b).expect("rope");
    let rope_guard = roots.pin(rope);
    assert_eq!(interner.len(), 2);
    assert!(string_data(&heap, rope).is_rope());
    assert!(!string_data(&heap, rope).is_latin1());

    let joined = interner.intern_string(&mut heap, rope).expect("internar rope");
    assert_eq!(interner.len(), 3);
    let direct = interner.intern_units(&mut heap, &[0x61, 0x62]).expect("direto");
    assert_eq!(joined, direct);
    assert!(interner.contains(&[0x61, 0x62]));
    let _joined_guard = roots.pin(joined);
    drop(rope_guard);
    let stats = heap.collect();
    assert_eq!(stats.freed, 1, "o rope temporario some, o internado fica");
}

#[test]
fn interner_deduplicates_and_keeps_strings_rooted() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let mut interner = StringInterner::new(&roots);
    assert!(interner.is_empty());
    assert_eq!(interner.len(), 0);

    let hello_units = [0x68, 0x65, 0x6C, 0x6C, 0x6F];
    let first = interner
        .intern_units(&mut heap, &hello_units)
        .expect("internar");
    let second = interner
        .intern_units(&mut heap, &hello_units)
        .expect("reinternar");
    assert_eq!(first, second);
    assert_eq!(interner.len(), 1);
    assert!(interner.contains(&hello_units));
    assert!(!interner.contains(&[0x78]));

    let other = interner.intern_units(&mut heap, &[0x78]).expect("outra");
    assert_ne!(first, other);
    assert_eq!(interner.len(), 2);

    let same = interner
        .intern_string(&mut heap, first)
        .expect("internar linear");
    assert_eq!(same, first);
    assert_eq!(interner.len(), 2);

    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert_eq!(stats.freed, 0);
    assert!(heap.is_alive(cell_of(first)));
    assert!(heap.is_alive(cell_of(other)));
    assert_eq!(
        string_units(&heap, first).expect("unidades"),
        hello_units.to_vec()
    );

    drop(interner);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 2);
}
