use crate::{PropertyKey, ShapeTable};

#[test]
fn same_text_gives_same_id() {
    let a = PropertyKey::from_utf8("length");
    let b = PropertyKey::from_utf16(&"length".encode_utf16().collect::<Vec<_>>());
    assert_eq!(a, b);
    assert_eq!(a.id(), b.id());
    assert_eq!(PropertyKey::lookup_utf16(&"length".encode_utf16().collect::<Vec<_>>()), Some(a));
}

#[test]
fn lookup_does_not_insert() {
    let units: Vec<u16> = "chave-nunca-vista-42".encode_utf16().collect();
    assert_eq!(PropertyKey::lookup_utf16(&units), None);
    let key = PropertyKey::from_utf16(&units);
    assert_eq!(PropertyKey::lookup_utf16(&units), Some(key));
}

#[test]
fn preserves_lone_surrogates_and_distinct_texts() {
    let lone = PropertyKey::from_utf16(&[0xD800]);
    let text = PropertyKey::from_utf8("a");
    assert_ne!(lone, text);
    assert_eq!(lone.as_utf16(), &[0xD800]);
    let pair = PropertyKey::from_utf16(&[0xD83D, 0xDE00]);
    assert_eq!(pair.as_utf16(), &[0xD83D, 0xDE00]);
    assert_ne!(pair, PropertyKey::from_utf16(&[0xD83D, 0xDE01]));
}

#[test]
fn array_indices_follow_ecmascript_rules() {
    assert_eq!(PropertyKey::from_utf8("0").array_index(), Some(0));
    assert_eq!(PropertyKey::from_utf8("42").array_index(), Some(42));
    assert_eq!(PropertyKey::from_utf8("4294967294").array_index(), Some(4_294_967_294));
    assert_eq!(PropertyKey::from_utf8("4294967295").array_index(), None);
    assert_eq!(PropertyKey::from_utf8("01").array_index(), None);
    assert_eq!(PropertyKey::from_utf8("-0").array_index(), None);
    assert_eq!(PropertyKey::from_utf8("").array_index(), None);
    assert_eq!(PropertyKey::from_utf8("x").array_index(), None);
}

#[test]
fn shape_finds_units_without_interned_key() {
    let mut table = ShapeTable::new();
    let a = PropertyKey::from_utf8("alpha");
    let b = PropertyKey::from_utf8("beta");
    let (shape, _, _) = table.insert_key(ShapeId::ROOT, &a).unwrap();
    let (shape, _, _) = table.insert_key(shape, &b).unwrap();
    assert_eq!(table.find_units(shape, &"alpha".encode_utf16().collect::<Vec<_>>()), Some(0));
    assert_eq!(table.find_units(shape, &"beta".encode_utf16().collect::<Vec<_>>()), Some(1));
    assert_eq!(table.find_units(shape, &"gama".encode_utf16().collect::<Vec<_>>()), None);
}

use crate::ShapeId;
