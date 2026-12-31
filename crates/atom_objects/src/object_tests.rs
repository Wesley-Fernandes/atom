//! Testes de chaves, shapes e ordem de propriedades de objetos.

use crate::{
    HeapCell, JsHeap, ObjectError, PropertyKey, ShapeId, ShapeTable, alloc_object, alloc_string,
    object_delete, object_get, object_has_own, object_own_keys, object_set, string_units,
};

fn key(value: &str) -> PropertyKey {
    PropertyKey::from_utf8(value)
}

fn object_shape(heap: &JsHeap, value: atom_value::Value) -> ShapeId {
    let cell = value.as_cell().expect("célula");
    match heap.get(cell).expect("célula viva").data() {
        HeapCell::Object(object) => object.shape(),
        other => panic!("esperado objeto, veio {other:?}"),
    }
}

fn object_values(heap: &JsHeap, value: atom_value::Value) -> Vec<atom_value::Value> {
    let cell = value.as_cell().expect("célula");
    match heap.get(cell).expect("célula viva").data() {
        HeapCell::Object(object) => object.values().to_vec(),
        other => panic!("esperado objeto, veio {other:?}"),
    }
}

fn keys(heap: &JsHeap, shapes: &ShapeTable, object: atom_value::Value) -> Vec<Vec<u16>> {
    object_own_keys(heap, shapes, object)
        .expect("chaves")
        .into_iter()
        .map(|key| key.as_utf16().to_vec())
        .collect()
}

fn key_units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

#[test]
fn array_index_rules_follow_ecmascript() {
    assert_eq!(key("0").array_index(), Some(0));
    assert_eq!(key("1").array_index(), Some(1));
    assert_eq!(key("42").array_index(), Some(42));
    assert_eq!(key("4294967294").array_index(), Some(4_294_967_294));
    assert_eq!(key("4294967295").array_index(), None);
    assert_eq!(key("01").array_index(), None);
    assert_eq!(key("-0").array_index(), None);
    assert_eq!(key("1.0").array_index(), None);
    assert_eq!(key(" 1").array_index(), None);
    assert_eq!(key("").array_index(), None);
    assert_eq!(key("a").array_index(), None);
    let surrogate = PropertyKey::from_utf16(&[0xD800]);
    assert_eq!(surrogate.array_index(), None);
    assert_eq!(surrogate.as_utf16(), &[0xD800]);
}

#[test]
fn property_order_puts_array_indices_first_then_insertion_order() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let mut shapes = ShapeTable::new();
    let object = alloc_object(&mut heap).expect("objeto");
    let _handle = scope.handle(object);

    let insertion = ["b", "10", "2", "a", "0", "01", "4294967294", "4294967295"];
    for (index, name) in insertion.iter().enumerate() {
        object_set(
            &mut heap,
            &mut shapes,
            object,
            key(name),
            atom_value::Value::from_i32(index as i32),
        )
        .expect("definir propriedade");
    }
    let expected = ["0", "2", "10", "4294967294", "b", "a", "01", "4294967295"];
    assert_eq!(
        keys(&heap, &shapes, object),
        expected
            .iter()
            .map(|name| key_units(name))
            .collect::<Vec<_>>()
    );

    assert_eq!(
        object_get(&heap, &shapes, object, &key("10")),
        Some(atom_value::Value::from_i32(1))
    );
    assert!(object_has_own(&heap, &shapes, object, &key("2")));
    assert!(!object_has_own(&heap, &shapes, object, &key("missing")));

    // Atualizar uma chave existente não muda a ordem.
    object_set(
        &mut heap,
        &mut shapes,
        object,
        key("a"),
        atom_value::Value::from_i32(99),
    )
    .expect("atualizar");
    assert_eq!(
        keys(&heap, &shapes, object),
        expected
            .iter()
            .map(|name| key_units(name))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        object_get(&heap, &shapes, object, &key("a")),
        Some(atom_value::Value::from_i32(99))
    );

    assert_eq!(
        object_delete(&mut heap, &mut shapes, object, &key("a")),
        Ok(true)
    );
    assert_eq!(
        object_delete(&mut heap, &mut shapes, object, &key("a")),
        Ok(false)
    );
    assert!(!object_has_own(&heap, &shapes, object, &key("a")));
    let after_delete = ["0", "2", "10", "4294967294", "b", "01", "4294967295"];
    assert_eq!(
        keys(&heap, &shapes, object),
        after_delete
            .iter()
            .map(|name| key_units(name))
            .collect::<Vec<_>>()
    );

    // Reinserir "a" a coloca no fim da ordem de inserção.
    object_set(
        &mut heap,
        &mut shapes,
        object,
        key("a"),
        atom_value::Value::from_i32(7),
    )
    .expect("reinserir");
    let after_readd = ["0", "2", "10", "4294967294", "b", "01", "4294967295", "a"];
    assert_eq!(
        keys(&heap, &shapes, object),
        after_readd
            .iter()
            .map(|name| key_units(name))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        object_get(&heap, &shapes, object, &key("a")),
        Some(atom_value::Value::from_i32(7))
    );
    assert_eq!(object_values(&heap, object).len(), after_readd.len());
}

#[test]
fn shapes_are_shared_and_transitions_are_cached() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let mut shapes = ShapeTable::new();
    assert_eq!(shapes.shape_count(), 1);
    assert_eq!(shapes.root(), ShapeId::ROOT);

    let first = alloc_object(&mut heap).expect("objeto 1");
    let _first_handle = scope.handle(first);
    let second = alloc_object(&mut heap).expect("objeto 2");
    let _second_handle = scope.handle(second);
    assert_eq!(object_shape(&heap, first), shapes.root());

    object_set(
        &mut heap,
        &mut shapes,
        first,
        key("a"),
        atom_value::Value::from_i32(1),
    )
    .expect("a em 1");
    assert_eq!(shapes.shape_count(), 2);
    object_set(
        &mut heap,
        &mut shapes,
        first,
        key("b"),
        atom_value::Value::from_i32(2),
    )
    .expect("b em 1");
    assert_eq!(shapes.shape_count(), 3);

    object_set(
        &mut heap,
        &mut shapes,
        second,
        key("a"),
        atom_value::Value::from_i32(10),
    )
    .expect("a em 2");
    object_set(
        &mut heap,
        &mut shapes,
        second,
        key("b"),
        atom_value::Value::from_i32(20),
    )
    .expect("b em 2");
    assert_eq!(shapes.shape_count(), 3);
    assert_eq!(object_shape(&heap, first), object_shape(&heap, second));

    // Atualizar valor existente reutiliza a shape.
    object_set(
        &mut heap,
        &mut shapes,
        first,
        key("a"),
        atom_value::Value::from_i32(11),
    )
    .expect("atualizar a");
    assert_eq!(shapes.shape_count(), 3);
    assert_eq!(object_shape(&heap, first), object_shape(&heap, second));

    // Remoção cria transição nova sem afetar o outro objeto.
    let old_shape = object_shape(&heap, second);
    assert_eq!(
        object_delete(&mut heap, &mut shapes, first, &key("a")),
        Ok(true)
    );
    assert_eq!(shapes.shape_count(), 4);
    assert_ne!(object_shape(&heap, first), old_shape);
    assert_eq!(object_shape(&heap, second), old_shape);
    assert_eq!(keys(&heap, &shapes, first), vec![key_units("b")]);
    assert_eq!(
        keys(&heap, &shapes, second),
        vec![key_units("a"), key_units("b")]
    );
    assert_eq!(
        object_get(&heap, &shapes, first, &key("b")),
        Some(atom_value::Value::from_i32(2))
    );
    assert_eq!(object_get(&heap, &shapes, first, &key("a")), None);
}

#[test]
fn large_shapes_index_lookup_and_keep_enumeration_order_on_removal() {
    let mut shapes = ShapeTable::new();
    let mut shape = shapes.root();
    let names: Vec<String> = (0..500).map(|index| format!("prop_{index:04}")).collect();
    let keys: Vec<PropertyKey> = names.iter().map(|name| key(name)).collect();

    for (slot, (name, property)) in names.iter().zip(keys.iter()).enumerate() {
        let (next, inserted_slot, added) = shapes
            .insert_key(shape, property)
            .expect("transição de inserção");
        assert!(added);
        assert_eq!(inserted_slot, slot);
        shape = next;
        assert_eq!(shapes.find(shape, &keys[0]), Some(0));
        assert_eq!(shapes.find(shape, property), Some(slot));
        assert_eq!(
            shapes.find_units(shape, &key_units(name)),
            Some(slot),
            "find_units divergiu para {name}"
        );
    }

    // A shape final é compartilhada: reinserir não cria transição.
    let shape_count = shapes.shape_count();
    let (same, slot, added) = shapes
        .insert_key(shape, &keys[499])
        .expect("reinserção de chave existente");
    assert!(!added);
    assert_eq!(same, shape);
    assert_eq!(slot, 499);
    assert_eq!(shapes.shape_count(), shape_count);
    assert_eq!(shapes.find(shape, &keys[250]), Some(250));
    assert_eq!(shapes.find(shape, &key("ausente")), None);
    assert_eq!(shapes.find_units(shape, &key_units("ausente")), None);
    assert_eq!(shapes.keys(shape).expect("chaves"), keys);

    // Remoção da primeira chave cria uma shape base com ordem preservada.
    let (without_first, removed_slot) = shapes
        .delete_key(shape, &keys[0])
        .expect("remoção da primeira chave");
    assert_eq!(removed_slot, 0);
    let expected_after_first: Vec<PropertyKey> = keys[1..].to_vec();
    assert_eq!(
        shapes.keys(without_first).expect("chaves após remoção"),
        expected_after_first
    );
    assert_eq!(shapes.find(without_first, &keys[0]), None);
    assert_eq!(
        shapes.find_units(without_first, &key_units("prop_0000")),
        None
    );
    assert_eq!(shapes.find(without_first, &keys[1]), Some(0));
    assert_eq!(shapes.find(without_first, &keys[499]), Some(498));
    assert_eq!(
        shapes.find_units(without_first, &key_units("prop_0499")),
        Some(498)
    );

    // Remoção no meio de uma base grande também mantém os índices corretos.
    let (without_middle, middle_slot) = shapes
        .delete_key(without_first, &keys[250])
        .expect("remoção no meio");
    assert_eq!(middle_slot, 249);
    let mut expected_after_middle = expected_after_first;
    expected_after_middle.remove(249);
    assert_eq!(
        shapes
            .keys(without_middle)
            .expect("chaves após remoção no meio"),
        expected_after_middle
    );
    assert_eq!(shapes.find(without_middle, &keys[250]), None);
    assert_eq!(
        shapes.find_units(without_middle, &key_units("prop_0250")),
        None
    );
    assert_eq!(shapes.find(without_middle, &keys[249]), Some(248));
    assert_eq!(shapes.find(without_middle, &keys[499]), Some(497));

    // A transição de remoção fica em cache.
    let (cached_shape, cached_slot) = shapes
        .delete_key(without_first, &keys[250])
        .expect("remoção cacheada");
    assert_eq!(cached_shape, without_middle);
    assert_eq!(cached_slot, 249);

    // Inserção após remoção anexa ao fim e continua encontrável.
    let extra = key("extra");
    let (extended, extra_slot, added) = shapes
        .insert_key(without_middle, &extra)
        .expect("inserção após remoção");
    assert!(added);
    assert_eq!(extra_slot, 498);
    assert_eq!(shapes.find(extended, &extra), Some(498));
    assert_eq!(shapes.find_units(extended, &key_units("extra")), Some(498));
    assert_eq!(shapes.find(extended, &keys[499]), Some(497));
    let mut expected_extended = expected_after_middle;
    expected_extended.push(extra);
    assert_eq!(
        shapes.keys(extended).expect("chaves finais"),
        expected_extended
    );
}

#[test]
fn object_keys_preserve_lone_surrogates_and_operations_reject_non_objects() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let mut shapes = ShapeTable::new();
    let object = alloc_object(&mut heap).expect("objeto");
    let _handle = scope.handle(object);

    let surrogate_key = PropertyKey::from_utf16(&[0xD800]);
    object_set(
        &mut heap,
        &mut shapes,
        object,
        surrogate_key.clone(),
        atom_value::Value::TRUE,
    )
    .expect("chave surrogate");
    assert_eq!(
        object_get(&heap, &shapes, object, &surrogate_key),
        Some(atom_value::Value::TRUE)
    );
    assert_eq!(
        object_own_keys(&heap, &shapes, object),
        Ok(vec![surrogate_key])
    );

    let undefined = atom_value::Value::UNDEFINED;
    assert_eq!(
        object_set(
            &mut heap,
            &mut shapes,
            undefined,
            key("a"),
            atom_value::Value::TRUE
        ),
        Err(ObjectError::NotObject)
    );
    assert_eq!(object_get(&heap, &shapes, undefined, &key("a")), None);
    assert!(!object_has_own(&heap, &shapes, undefined, &key("a")));
    assert_eq!(
        object_delete(&mut heap, &mut shapes, undefined, &key("a")),
        Err(ObjectError::NotObject)
    );
    assert_eq!(
        object_own_keys(&heap, &shapes, undefined),
        Err(ObjectError::NotObject)
    );
    // Um array não é objeto comum para estas operações.
    let array = crate::alloc_array(&mut heap).expect("array");
    let _array_handle = scope.handle(array);
    assert_eq!(
        object_set(
            &mut heap,
            &mut shapes,
            array,
            key("a"),
            atom_value::Value::TRUE
        ),
        Err(ObjectError::NotObject)
    );
}

#[test]
fn object_values_keep_cell_references_alive_through_gc() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let mut shapes = ShapeTable::new();

    let object = alloc_object(&mut heap).expect("objeto");
    let object_handle = scope.handle(object);
    let string = alloc_string(&mut heap, &[0x6F, 0x69]).expect("string");
    let guard = roots.pin(string);
    object_set(&mut heap, &mut shapes, object, key("texto"), string).expect("definir");
    drop(guard);

    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert!(heap.is_alive(string.as_cell().expect("célula")));
    let stored = object_get(&heap, &shapes, object_handle.get(), &key("texto")).expect("valor");
    assert_eq!(
        string_units(&heap, stored).expect("unidades"),
        vec![0x6F, 0x69]
    );

    drop(scope);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 2);
}

#[test]
fn layout_uses_inline_slots_overflow_and_dictionary() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let mut shapes = ShapeTable::new();
    let object = alloc_object(&mut heap).expect("objeto");
    let _handle = scope.handle(object);
    for index in 0..7 {
        object_set(
            &mut heap,
            &mut shapes,
            object,
            key(&format!("p{index}")),
            atom_value::Value::from_i32(index),
        )
        .expect("set");
    }
    let data = match heap.get(object.as_cell().unwrap()).unwrap().data() {
        HeapCell::Object(data) => data,
        _ => panic!("objeto"),
    };
    assert_eq!(data.slot_len(), 7);
    assert!(!data.is_dictionary());
    assert_eq!(data.slot_get(6), Some(atom_value::Value::from_i32(6)));
    assert_eq!(
        object_get(&heap, &shapes, object, &key("p5")),
        Some(atom_value::Value::from_i32(5))
    );

    // Apagar e recriar a mesma propriedade muitas vezes leva a modo
    // dicionário e para de criar shapes.
    for _ in 0..8 {
        assert!(object_delete(&mut heap, &mut shapes, object, &key("p0")).unwrap());
        object_set(
            &mut heap,
            &mut shapes,
            object,
            key("p0"),
            atom_value::Value::from_i32(99),
        )
        .unwrap();
    }
    let shapes_after_switch = shapes.shape_count();
    for _ in 0..40 {
        assert!(object_delete(&mut heap, &mut shapes, object, &key("p0")).unwrap());
        object_set(
            &mut heap,
            &mut shapes,
            object,
            key("p0"),
            atom_value::Value::from_i32(100),
        )
        .unwrap();
    }
    assert_eq!(shapes.shape_count(), shapes_after_switch);
    assert_eq!(
        object_get(&heap, &shapes, object, &key("p0")),
        Some(atom_value::Value::from_i32(100))
    );
    assert_eq!(object_get(&heap, &shapes, object, &key("p6")), Some(atom_value::Value::from_i32(6)));
    let keys_now = keys(&heap, &shapes, object);
    assert_eq!(keys_now.len(), 7);
    assert_eq!(keys_now[0], key_units("p1"));
    assert_eq!(keys_now[6], key_units("p0"));
    let data = match heap.get(object.as_cell().unwrap()).unwrap().data() {
        HeapCell::Object(data) => data,
        _ => panic!("objeto"),
    };
    assert!(data.is_dictionary());
}

#[test]
fn function_cell_has_direct_fields_and_common_properties() {
    use crate::{FunctionData, function_data, function_data_mut};
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let mut shapes = ShapeTable::new();
    let env = atom_value::Value::from_i32(7);
    let function = crate::alloc_function(
        &mut heap,
        FunctionData::new(
            None,
            env,
            atom_value::Value::UNDEFINED,
            atom_value::Value::UNDEFINED,
            atom_value::Value::UNDEFINED,
            Some(42),
            true,
        ),
    )
    .expect("função");
    let _handle = scope.handle(function);
    let data = function_data(&heap, function).expect("dados diretos");
    assert_eq!(data.env(), env);
    assert_eq!(data.native_id(), Some(42));
    assert!(data.is_constructable());
    function_data_mut(&mut heap, function)
        .unwrap()
        .set_home(atom_value::Value::from_i32(9));
    assert_eq!(
        function_data(&heap, function).unwrap().home(),
        atom_value::Value::from_i32(9)
    );
    object_set(
        &mut heap,
        &mut shapes,
        function,
        key("extra"),
        atom_value::Value::from_i32(3),
    )
    .expect("propriedade comum");
    assert_eq!(
        object_get(&heap, &shapes, function, &key("extra")),
        Some(atom_value::Value::from_i32(3))
    );
    assert!(object_has_own(&heap, &shapes, function, &key("extra")));
    assert_eq!(keys(&heap, &shapes, function), vec![key_units("extra")]);
}

#[test]
fn moving_heap_updates_references_in_all_object_payloads() {
    use crate::{
        FunctionData, SymbolData, alloc_array, array_get, array_set, concat_strings,
        function_data, object_shape_id, string_units,
    };

    let mut heap = JsHeap::new();
    heap.set_moving(true);
    let roots = heap.roots();
    let mut shapes = ShapeTable::new();

    let leaf = alloc_object(&mut heap).expect("folha");
    let leaf_guard = roots.pin(leaf);
    let other = alloc_object(&mut heap).expect("outra folha");
    let other_guard = roots.pin(other);

    let object = alloc_object(&mut heap).expect("objeto");
    let object_guard = roots.pin(object);
    for index in 0..6 {
        object_set(
            &mut heap,
            &mut shapes,
            object,
            PropertyKey::from_utf8(&format!("p{index}")),
            if index % 2 == 0 {
                leaf_guard.value()
            } else {
                other_guard.value()
            },
        )
        .expect("prop");
    }

    let array = alloc_array(&mut heap).expect("array");
    let array_guard = roots.pin(array);
    array_set(&mut heap, array, 0, leaf_guard.value()).expect("elemento");
    array_set(&mut heap, array, 2000, other_guard.value()).expect("esparso");

    let left = alloc_string(&mut heap, &[b'a' as u16, b'b' as u16]).expect("left");
    let left_guard = roots.pin(left);
    let right = alloc_string(&mut heap, &[b'c' as u16, b'd' as u16]).expect("right");
    let right_guard = roots.pin(right);
    let rope = concat_strings(&mut heap, left_guard.value(), right_guard.value()).expect("rope");
    let rope_guard = roots.pin(rope);

    let symbol = heap
        .alloc(HeapCell::Symbol(SymbolData::new(7, leaf_guard.value(), false)))
        .expect("symbol");
    let symbol_guard = roots.pin(symbol);

    let function = crate::alloc_function(
        &mut heap,
        FunctionData::new(
            None,
            leaf_guard.value(),
            other_guard.value(),
            leaf_guard.value(),
            other_guard.value(),
            None,
            false,
        ),
    )
    .expect("função");
    let function_guard = roots.pin(function);
    object_set(
        &mut heap,
        &mut shapes,
        function,
        key("comum"),
        leaf_guard.value(),
    )
    .expect("prop comum");

    // Uma nova alocação realoca todas as células vivas e reescreve tudo.
    let _force = alloc_array(&mut heap).expect("força realocação");
    let _force_guard = roots.pin(_force);

    let leaf_now = leaf_guard.value();
    let other_now = other_guard.value();
    let object_now = object_guard.value();
    assert_eq!(
        object_get(&heap, &shapes, object_now, &key("p0")),
        Some(leaf_now)
    );
    assert_eq!(
        object_get(&heap, &shapes, object_now, &key("p5")),
        Some(other_now)
    );
    assert!(object_shape_id(&heap, object_now).is_some());

    let array_now = array_guard.value();
    assert_eq!(array_get(&heap, array_now, 0), Some(leaf_now));
    assert_eq!(array_get(&heap, array_now, 2000), Some(other_now));

    let rope_now = rope_guard.value();
    assert_eq!(
        string_units(&heap, rope_now).expect("unidades"),
        "abcd".encode_utf16().collect::<Vec<u16>>()
    );
    let symbol_now = symbol_guard.value();
    match heap.get(symbol_now.as_cell().unwrap()).expect("símbolo").data() {
        HeapCell::Symbol(data) => assert_eq!(data.description, leaf_now),
        other => panic!("símbolo esperado, veio {other:?}"),
    }
    let function_now = function_guard.value();
    let data = function_data(&heap, function_now).expect("função");
    assert_eq!(data.env(), leaf_now);
    assert_eq!(data.this(), other_now);
    assert_eq!(data.home(), leaf_now);
    assert_eq!(data.new_target(), other_now);
    assert_eq!(
        object_get(&heap, &shapes, function_now, &key("comum")),
        Some(leaf_now)
    );
}
