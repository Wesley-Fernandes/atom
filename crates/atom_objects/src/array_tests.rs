//! Testes de arrays por tipo de elemento, buracos e transições.

use atom_value::Value;

use crate::{
    ElementsKind, JsHeap, ObjectError, alloc_array, alloc_string, array_delete, array_get,
    array_is_holey, array_kind, array_length, array_set, array_set_length, string_units,
};

fn cell_of(value: Value) -> atom_value::CellId {
    value.as_cell().expect("Value de célula")
}

#[test]
fn array_starts_int32_and_transitions_to_double_and_generic() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let array = alloc_array(&mut heap).expect("array");
    let _handle = scope.handle(array);

    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Int32));
    assert_eq!(array_is_holey(&heap, array), Some(false));
    assert_eq!(array_length(&heap, array), Some(0));
    assert_eq!(array_get(&heap, array, 0), None);

    array_set(&mut heap, array, 0, Value::from_i32(1)).expect("índice 0");
    array_set(&mut heap, array, 1, Value::from_i32(2)).expect("índice 1");
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Int32));
    assert_eq!(array_is_holey(&heap, array), Some(false));
    assert_eq!(array_length(&heap, array), Some(2));
    assert_eq!(array_get(&heap, array, 0), Some(Value::from_i32(1)));
    assert_eq!(array_get(&heap, array, 1), Some(Value::from_i32(2)));

    // Inserir um double promove Int32 -> Double preservando os inteiros.
    array_set(&mut heap, array, 2, Value::from_f64(2.5)).expect("double");
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Double));
    assert_eq!(array_is_holey(&heap, array), Some(false));
    assert_eq!(array_length(&heap, array), Some(3));
    assert_eq!(array_get(&heap, array, 0).expect("0").as_f64(), Ok(1.0));
    assert_eq!(array_get(&heap, array, 2), Some(Value::from_f64(2.5)));

    // Inserir um valor não numérico promove Double -> Generic.
    array_set(&mut heap, array, 3, Value::TRUE).expect("genérico");
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Generic));
    assert_eq!(array_length(&heap, array), Some(4));
    assert_eq!(array_get(&heap, array, 0).expect("0").as_f64(), Ok(1.0));
    assert_eq!(array_get(&heap, array, 2), Some(Value::from_f64(2.5)));
    assert_eq!(array_get(&heap, array, 3), Some(Value::TRUE));

    // Generic não volta para tipos mais específicos.
    array_set(&mut heap, array, 4, Value::from_i32(9)).expect("int em generic");
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Generic));
    assert_eq!(array_get(&heap, array, 4), Some(Value::from_i32(9)));
    array_set(&mut heap, array, 0, Value::from_i32(7)).expect("atualizar int");
    assert_eq!(array_get(&heap, array, 0), Some(Value::from_i32(7)));
}

#[test]
fn array_holes_and_length_transitions() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let array = alloc_array(&mut heap).expect("array");
    let _handle = scope.handle(array);

    array_set(&mut heap, array, 0, Value::from_i32(1)).expect("0");
    // Índice além do comprimento cria buracos no meio.
    array_set(&mut heap, array, 3, Value::from_i32(4)).expect("3");
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Int32));
    assert_eq!(array_is_holey(&heap, array), Some(true));
    assert_eq!(array_length(&heap, array), Some(4));
    assert_eq!(array_get(&heap, array, 0), Some(Value::from_i32(1)));
    assert_eq!(array_get(&heap, array, 1), None);
    assert_eq!(array_get(&heap, array, 2), None);
    assert_eq!(array_get(&heap, array, 3), Some(Value::from_i32(4)));

    // Preencher um buraco mantém a flag holey, e double promove o tipo.
    array_set(&mut heap, array, 1, Value::from_f64(2.5)).expect("1 double");
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Double));
    assert_eq!(array_is_holey(&heap, array), Some(true));
    assert_eq!(array_get(&heap, array, 0).expect("0").as_f64(), Ok(1.0));
    assert_eq!(array_get(&heap, array, 1), Some(Value::from_f64(2.5)));
    assert_eq!(array_get(&heap, array, 2), None);

    assert_eq!(array_delete(&mut heap, array, 3), Ok(true));
    assert_eq!(array_get(&heap, array, 3), None);
    assert_eq!(array_length(&heap, array), Some(4));
    assert_eq!(array_delete(&mut heap, array, 10), Ok(false));

    array_set_length(&mut heap, array, 2).expect("encolher");
    assert_eq!(array_length(&heap, array), Some(2));
    assert_eq!(array_get(&heap, array, 2), None);
    assert_eq!(array_get(&heap, array, 1), Some(Value::from_f64(2.5)));

    array_set_length(&mut heap, array, 5).expect("crescer");
    assert_eq!(array_length(&heap, array), Some(5));
    assert_eq!(array_is_holey(&heap, array), Some(true));
    assert_eq!(array_get(&heap, array, 4), None);

    array_set_length(&mut heap, array, 0).expect("zerar");
    assert_eq!(array_length(&heap, array), Some(0));
    assert_eq!(array_get(&heap, array, 0), None);
    assert_eq!(array_delete(&mut heap, array, 0), Ok(false));

    // Length máximo: índice `u32::MAX` excederia o comprimento máximo.
    assert_eq!(
        array_set(&mut heap, array, u32::MAX, Value::from_i32(1)),
        Err(ObjectError::LengthOverflow)
    );

    // Buraco em array genérico também é representado por `Value::EMPTY`.
    let generic = alloc_array(&mut heap).expect("array genérico");
    let _generic_handle = scope.handle(generic);
    array_set(&mut heap, generic, 0, Value::TRUE).expect("0 true");
    array_set(&mut heap, generic, 2, Value::FALSE).expect("2 false");
    assert_eq!(array_kind(&heap, generic), Some(ElementsKind::Generic));
    assert_eq!(array_is_holey(&heap, generic), Some(true));
    assert_eq!(array_get(&heap, generic, 0), Some(Value::TRUE));
    assert_eq!(array_get(&heap, generic, 1), None);
    assert_eq!(array_get(&heap, generic, 2), Some(Value::FALSE));
}

#[test]
fn array_holds_cell_references_through_gc() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let array = alloc_array(&mut heap).expect("array");
    let array_handle = scope.handle(array);

    let string = alloc_string(&mut heap, &[0x61]).expect("string");
    let guard = roots.pin(string);
    array_set(&mut heap, array, 0, string).expect("elemento string");
    drop(guard);
    assert_eq!(array_kind(&heap, array), Some(ElementsKind::Generic));

    let stats = heap.collect();
    assert_eq!(stats.live, 2);
    assert!(heap.is_alive(cell_of(string)));
    let stored = array_get(&heap, array_handle.get(), 0).expect("elemento");
    assert_eq!(string_units(&heap, stored).expect("unidades"), vec![0x61]);

    drop(scope);
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 2);
}

#[test]
fn non_arrays_are_rejected() {
    let mut heap = JsHeap::new();
    let not_array = Value::UNDEFINED;
    assert_eq!(array_get(&heap, not_array, 0), None);
    assert_eq!(array_length(&heap, not_array), None);
    assert_eq!(array_kind(&heap, not_array), None);
    assert_eq!(array_is_holey(&heap, not_array), None);
    assert_eq!(
        array_set(&mut heap, not_array, 0, Value::TRUE),
        Err(ObjectError::NotArray)
    );
    assert_eq!(
        array_delete(&mut heap, not_array, 0),
        Err(ObjectError::NotArray)
    );
    assert_eq!(
        array_set_length(&mut heap, not_array, 1),
        Err(ObjectError::NotArray)
    );

    let object = crate::alloc_object(&mut heap).expect("objeto");
    assert_eq!(
        array_set(&mut heap, object, 0, Value::TRUE),
        Err(ObjectError::NotArray)
    );
}

#[test]
fn array_high_index_switches_to_sparse_without_growing() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let scope = roots.handle_scope();
    let array = alloc_array(&mut heap).expect("array");
    let _handle = scope.handle(array);
    array_set(&mut heap, array, 0, Value::from_i32(1)).unwrap();
    array_set(&mut heap, array, 1, Value::from_i32(2)).unwrap();
    array_set(&mut heap, array, 1_000_000, Value::from_i32(3)).unwrap();
    assert_eq!(array_length(&heap, array), Some(1_000_001));
    assert_eq!(array_is_holey(&heap, array), Some(true));
    assert_eq!(array_get(&heap, array, 0), Some(Value::from_i32(1)));
    assert_eq!(array_get(&heap, array, 1), Some(Value::from_i32(2)));
    assert_eq!(array_get(&heap, array, 500), None);
    assert_eq!(array_get(&heap, array, 1_000_000), Some(Value::from_i32(3)));
    array_set(&mut heap, array, 999_999, Value::from_i32(9)).unwrap();
    assert_eq!(array_get(&heap, array, 999_999), Some(Value::from_i32(9)));
    array_set_length(&mut heap, array, 10).unwrap();
    assert_eq!(array_length(&heap, array), Some(10));
    assert_eq!(array_get(&heap, array, 1_000_000), None);
    assert_eq!(array_get(&heap, array, 9), None);
    array_set(&mut heap, array, 5, Value::from_f64(1.5)).unwrap();
    assert_eq!(array_get(&heap, array, 5), Some(Value::from_f64(1.5)));
}
