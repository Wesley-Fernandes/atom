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
