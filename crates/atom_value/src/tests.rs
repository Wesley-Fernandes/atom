//! Testes de layout, canonicalização e validação da codificação de `Value`.

use std::mem::{align_of, size_of};

use crate::value::{
    CANONICAL_NAN_BITS, PAYLOAD_MASK, RESERVED_GAP_MASK, TAG_CELL, TAG_EMPTY, TAG_FALSE, TAG_INT32,
    TAG_MASK, TAG_NULL, TAG_REGION_MASK, TAG_TRUE, TAG_UNDEFINED,
};
use crate::{CellId, Value, ValueError, ValueKind};

fn tagged(tag: u64, payload: u64) -> u64 {
    TAG_REGION_MASK | (tag << 48) | payload
}

#[test]
fn value_is_eight_bytes_and_transparent() {
    assert_eq!(size_of::<Value>(), 8);
    assert_eq!(size_of::<Value>(), size_of::<u64>());
    assert_eq!(align_of::<Value>(), align_of::<u64>());
    assert_eq!(size_of::<CellId>(), 4);
}

#[test]
fn immediates_live_in_negative_quiet_nan_tag_space() {
    assert_eq!(TAG_REGION_MASK, 0xFFF8_0000_0000_0000);
    assert_eq!(TAG_MASK, 0x0007_0000_0000_0000);
    assert_eq!(PAYLOAD_MASK, 0x0000_0000_FFFF_FFFF);
    assert_eq!(RESERVED_GAP_MASK, 0x0000_FFFF_0000_0000);
    assert_eq!(CANONICAL_NAN_BITS, 0x7FF8_0000_0000_0000);

    assert_eq!(Value::UNDEFINED.to_bits(), 0xFFF8_0000_0000_0000);
    assert_eq!(Value::NULL.to_bits(), 0xFFF9_0000_0000_0000);
    assert_eq!(Value::FALSE.to_bits(), 0xFFFA_0000_0000_0000);
    assert_eq!(Value::TRUE.to_bits(), 0xFFFB_0000_0000_0000);
    assert_eq!(Value::EMPTY.to_bits(), 0xFFFC_0000_0000_0000);
    assert_eq!(Value::from_i32(-1).to_bits(), 0xFFFD_0000_FFFF_FFFF);
    assert_eq!(
        Value::from_cell(CellId::new(0xDEAD_BEEF).expect("célula não zero")).to_bits(),
        0xFFFE_0000_DEAD_BEEF
    );

    for tag in [
        TAG_UNDEFINED,
        TAG_NULL,
        TAG_FALSE,
        TAG_TRUE,
        TAG_EMPTY,
        TAG_INT32,
        TAG_CELL,
    ] {
        let bits = match tag {
            TAG_UNDEFINED => Value::UNDEFINED.to_bits(),
            TAG_NULL => Value::NULL.to_bits(),
            TAG_FALSE => Value::FALSE.to_bits(),
            TAG_TRUE => Value::TRUE.to_bits(),
            TAG_EMPTY => Value::EMPTY.to_bits(),
            TAG_INT32 => Value::from_i32(42).to_bits(),
            TAG_CELL => Value::from_cell(CellId::new(1).expect("célula não zero")).to_bits(),
            _ => unreachable!("tag de imediato/célula"),
        };
        let expected = match tag {
            TAG_UNDEFINED | TAG_NULL | TAG_FALSE | TAG_TRUE | TAG_EMPTY => tagged(tag, 0),
            TAG_INT32 => tagged(tag, 42),
            TAG_CELL => tagged(tag, 1),
            _ => unreachable!("tag de imediato/célula"),
        };
        assert_eq!(bits, expected);
        assert_eq!(bits & RESERVED_GAP_MASK, 0);
        let as_float = f64::from_bits(bits);
        assert!(as_float.is_nan());
        assert!(as_float.is_sign_negative());
    }

    let canonical_nan = f64::from_bits(CANONICAL_NAN_BITS);
    assert!(canonical_nan.is_nan());
    assert!(canonical_nan.is_sign_positive());
    assert_eq!(CANONICAL_NAN_BITS & TAG_REGION_MASK, 0x7FF8_0000_0000_0000);
}

#[test]
fn immediate_accessors_and_kinds() {
    let values = [
        (Value::undefined(), ValueKind::Undefined, "undefined"),
        (Value::null(), ValueKind::Null, "null"),
        (Value::from_bool(false), ValueKind::Boolean, "false"),
        (Value::from_bool(true), ValueKind::Boolean, "true"),
        (Value::empty(), ValueKind::Empty, "<empty>"),
    ];
    for (value, kind, debug) in values {
        assert_eq!(value.kind(), kind);
        assert_eq!(format!("{value:?}"), debug);
        assert!(!value.is_number());
        assert!(value.as_f64().is_err());
    }

    assert!(Value::undefined().is_undefined());
    assert!(!Value::undefined().is_null());
    assert!(Value::null().is_null());
    assert!(Value::empty().is_empty());
    assert!(Value::from_bool(true).is_boolean());
    assert_eq!(Value::from_bool(true).as_bool(), Some(true));
    assert_eq!(Value::FALSE.as_bool(), Some(false));
    assert_eq!(Value::UNDEFINED.as_bool(), None);
    assert_eq!(Value::EMPTY.as_bool(), None);
    assert_eq!(Value::undefined(), Value::UNDEFINED);
    assert_eq!(Value::null(), Value::NULL);
    assert_eq!(Value::empty(), Value::EMPTY);
    assert_ne!(Value::TRUE, Value::from_i32(1));
}

#[test]
fn int32_round_trip_and_boundaries() {
    for int in [
        0,
        1,
        -1,
        42,
        -42,
        i32::MIN,
        i32::MAX,
        i32::MIN + 1,
        i32::MAX - 1,
    ] {
        let value = Value::from_i32(int);
        assert_eq!(value.kind(), ValueKind::Int32);
        assert!(value.is_int32());
        assert!(value.is_number());
        assert!(!value.is_double());
        assert_eq!(value.as_int32(), Some(int));
        assert_eq!(value.as_f64(), Ok(f64::from(int)));
        assert_eq!(value.to_bits() & RESERVED_GAP_MASK, 0);
        assert_eq!(value.to_bits() & TAG_MASK, TAG_INT32 << 48);
        assert_eq!(Value::from_bits(value.to_bits()), Ok(value));
        assert_eq!(format!("{value:?}"), int.to_string());
    }
    assert_eq!(Value::from_i32(i32::MIN).to_bits(), 0xFFFD_0000_8000_0000);
    assert_eq!(
        Value::from_i32(0x0102_0304).to_bits(),
        0xFFFD_0000_0102_0304
    );
}

#[test]
fn f64_canonicalization_preserves_values_and_negative_zero() {
    let positive_zero = Value::from_f64(0.0);
    assert_eq!(positive_zero, Value::from_i32(0));
    assert!(positive_zero.is_int32());
    assert_eq!(positive_zero.as_f64(), Ok(0.0));
    assert!(!positive_zero.as_f64().expect("número").is_sign_negative());

    let negative_zero = Value::from_f64(-0.0);
    assert!(negative_zero.is_double());
    assert_eq!(negative_zero.to_bits(), 0x8000_0000_0000_0000);
    assert_ne!(negative_zero, positive_zero);
    let as_float = negative_zero.as_f64().expect("número");
    assert_eq!(as_float.to_bits(), 0x8000_0000_0000_0000);
    assert!(as_float.is_sign_negative());

    for int in [i32::MIN, -1, 0, 1, 2, i32::MAX] {
        assert_eq!(Value::from_f64(f64::from(int)), Value::from_i32(int));
    }
    for double in [
        -2_147_483_649.0_f64,
        2_147_483_648.0_f64,
        0.5,
        -0.5,
        f64::MIN_POSITIVE,
        f64::MIN,
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1.0e300,
    ] {
        let value = Value::from_f64(double);
        assert!(value.is_double());
        assert_eq!(value.kind(), ValueKind::Double);
        assert_eq!(value.as_f64().expect("número").to_bits(), double.to_bits());
    }
    assert!(Value::from_f64(2_147_483_647.0).is_int32());
    assert!(Value::from_f64(2_147_483_648.0).is_double());
    assert!(Value::from_f64(-2_147_483_648.0).is_int32());
    assert!(Value::from_f64(-2_147_483_649.0).is_double());
}

#[test]
fn every_nan_is_canonicalized() {
    let canonical = Value::from_f64(f64::NAN);
    assert_eq!(canonical.to_bits(), CANONICAL_NAN_BITS);
    assert!(canonical.is_double());
    assert!(canonical.is_number());
    let as_float = canonical.as_f64().expect("número");
    assert!(as_float.is_nan());
    assert_eq!(as_float.to_bits(), CANONICAL_NAN_BITS);

    for bits in [
        0x7FF8_0000_0000_0000u64,
        0x7FF8_0000_0000_0001,
        0x7FF0_0000_0000_0001,
        0xFFF0_0000_0000_0001,
        0x7FFF_FFFF_FFFF_FFFF,
    ] {
        let value = Value::from_f64(f64::from_bits(bits));
        assert_eq!(value, canonical);
        assert_eq!(value.to_bits(), CANONICAL_NAN_BITS);
        assert_eq!(
            Value::from_bits(bits).expect("NaN fora de tag é canonicalizado"),
            canonical
        );
    }
    // Padrões de NaN que coincidem com tags também são canonicalizados como
    // número em `from_f64`; `from_bits` os decodifica como tags.
    for bits in [
        0xFFF8_0000_0000_0000u64,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFE_0000_0000_0001,
    ] {
        assert_eq!(
            Value::from_f64(f64::from_bits(bits)).to_bits(),
            CANONICAL_NAN_BITS
        );
    }
}

#[test]
fn from_bits_validates_every_tag_and_reserved_bits() {
    let immediates = [
        (TAG_UNDEFINED, Value::UNDEFINED),
        (TAG_NULL, Value::NULL),
        (TAG_FALSE, Value::FALSE),
        (TAG_TRUE, Value::TRUE),
        (TAG_EMPTY, Value::EMPTY),
    ];
    for (tag, expected) in immediates {
        assert_eq!(Value::from_bits(tagged(tag, 0)), Ok(expected));
        for payload in [1, 2, 0x8000_0000, 0xFFFF_FFFF] {
            assert_eq!(
                Value::from_bits(tagged(tag, payload)),
                Err(ValueError::InvalidPayload)
            );
        }
    }

    for payload in [0u64, 1, 2, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF] {
        let bits = tagged(TAG_INT32, payload);
        let value = Value::from_bits(bits).expect("int32 válido");
        assert_eq!(value.to_bits(), bits);
        assert_eq!(value.as_int32(), Some(payload as u32 as i32));
        assert_eq!(value.as_f64(), Ok(f64::from(payload as u32 as i32)));
    }

    assert_eq!(
        Value::from_bits(tagged(TAG_CELL, 0)),
        Err(ValueError::InvalidPayload)
    );
    for payload in [1u64, 2, 0x8000_0000, 0xFFFF_FFFF] {
        let value = Value::from_bits(tagged(TAG_CELL, payload)).expect("célula válida");
        assert_eq!(value.kind(), ValueKind::Cell);
        assert_eq!(value.as_cell().map(CellId::get), Some(payload as u32));
        assert_eq!(value.as_f64(), Err(ValueError::NotANumber));
    }

    assert_eq!(
        Value::from_bits(tagged(7, 0)),
        Err(ValueError::InvalidTag(7))
    );
    assert_eq!(
        Value::from_bits(tagged(7, 1)),
        Err(ValueError::InvalidTag(7))
    );

    for gap in [1u64 << 32, 1 << 40, 1 << 47, RESERVED_GAP_MASK] {
        for tag in 0..8 {
            assert_eq!(
                Value::from_bits(tagged(tag, 0) | gap),
                Err(ValueError::ReservedBitsSet),
                "tag {tag} com gap {gap:#x}"
            );
        }
    }

    let one = Value::from_bits(1.0_f64.to_bits()).expect("double");
    assert_eq!(one, Value::from_i32(1));
    let neg_zero = Value::from_bits((-0.0_f64).to_bits()).expect("double");
    assert_eq!(neg_zero.to_bits(), 0x8000_0000_0000_0000);
}

#[test]
fn cell_id_rejects_zero_and_round_trips() {
    assert_eq!(CellId::new(0), None);
    for index in [1u32, 2, 42, u32::MAX / 2, u32::MAX] {
        let cell = CellId::new(index).expect("índice não zero");
        assert_eq!(cell.get(), index);
        let value = Value::from_cell(cell);
        assert!(value.is_cell());
        assert_eq!(value.kind(), ValueKind::Cell);
        assert_eq!(value.as_cell(), Some(cell));
        assert_eq!(value.as_cell().expect("célula").get(), index);
        assert_eq!(value.as_int32(), None);
        assert_eq!(value.as_bool(), None);
        assert_eq!(value.as_f64(), Err(ValueError::NotANumber));
        assert_eq!(format!("{value:?}"), format!("cell({index})"));
    }
    assert_eq!(
        format!("{:?}", CellId::new(7).expect("célula")),
        "CellId(7)"
    );
}

#[test]
fn non_numbers_do_not_convert_to_nan() {
    let non_numbers = [
        Value::UNDEFINED,
        Value::NULL,
        Value::TRUE,
        Value::FALSE,
        Value::EMPTY,
        Value::from_cell(CellId::new(9).expect("célula")),
    ];
    for value in non_numbers {
        assert_eq!(value.as_f64(), Err(ValueError::NotANumber));
        assert!(!value.is_number());
        assert!(!value.is_double());
        assert!(!value.is_int32());
    }
}

#[test]
fn value_error_display_is_readable() {
    assert_eq!(ValueError::NotANumber.to_string(), "valor não é um número");
    assert_eq!(
        ValueError::InvalidTag(7).to_string(),
        "tag reservada 7 em Value"
    );
    assert!(
        ValueError::ReservedBitsSet
            .to_string()
            .contains("reservados")
    );
    assert!(ValueError::InvalidPayload.to_string().contains("payload"));
}
