//! Testes de propriedade de `Value` (MEM-01).
//!
//! Usam um gerador determinístico (SplitMix64) para não adicionar dependências
//! externas. Sob Miri o número de iterações é reduzido para manter o teste
//! rápido; fora dele cada propriedade cobre centenas de milhares de entradas.

use atom_value::{CellId, Value, ValueError, ValueKind};

const CANONICAL_NAN_BITS: u64 = 0x7FF8_0000_0000_0000;
const TAG_REGION_MASK: u64 = 0xFFF8_0000_0000_0000;
const RESERVED_GAP_MASK: u64 = 0x0000_FFFF_0000_0000;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn iterations(default: usize) -> usize {
    if cfg!(miri) {
        default.min(256)
    } else {
        default
    }
}

#[test]
fn property_every_f64_round_trips_with_canonical_nan() {
    let mut rng = SplitMix64(0x0123_4567_89AB_CDEF);
    let mut saw_nan = false;
    for _ in 0..iterations(250_000) {
        let bits = rng.next();
        let input = f64::from_bits(bits);
        let value = Value::from_f64(input);
        assert!(value.is_number());
        assert!(value.is_int32() || value.is_double());
        let output = value.as_f64().expect("número");
        if input.is_nan() {
            saw_nan = true;
            assert!(output.is_nan());
            assert_eq!(output.to_bits(), CANONICAL_NAN_BITS);
            assert_eq!(value.to_bits(), CANONICAL_NAN_BITS);
            assert_eq!(value.kind(), ValueKind::Double);
        } else {
            assert_eq!(output.to_bits(), bits, "bits {bits:#018x}");
            if value.is_int32() {
                assert_eq!(value.kind(), ValueKind::Int32);
                let int = value.as_int32().expect("int32");
                assert_eq!(f64::from(int).to_bits(), bits);
                assert!((i32::MIN..=i32::MAX).contains(&int));
            } else {
                assert_eq!(value.kind(), ValueKind::Double);
                assert_ne!(value.to_bits() & TAG_REGION_MASK, TAG_REGION_MASK);
            }
        }
    }
    assert!(saw_nan);
}

#[test]
fn property_all_int32_values_are_exact() {
    let mut rng = SplitMix64(0xDEAD_BEEF_CAFE_BABE);
    for _ in 0..iterations(100_000) {
        let int = rng.next() as u32 as i32;
        let value = Value::from_i32(int);
        assert_eq!(value.kind(), ValueKind::Int32);
        assert_eq!(value.as_int32(), Some(int));
        assert_eq!(value.as_f64(), Ok(f64::from(int)));
        assert_eq!(Value::from_f64(f64::from(int)), value);
        assert_eq!(Value::from_bits(value.to_bits()), Ok(value));
        assert_eq!(value.to_bits() & RESERVED_GAP_MASK, 0);
    }
}

#[test]
fn property_int32_normalization_matches_ecmascript_range() {
    let mut rng = SplitMix64(0x0F1E_2D3C_4B5A_6978);
    for _ in 0..iterations(100_000) {
        let delta = (rng.next() % 200_001) as i64 - 100_000;
        let base = [i32::MIN as i64, 0, i32::MAX as i64][(rng.next() % 3) as usize];
        let candidate = base + delta;
        let number = candidate as f64;
        let value = Value::from_f64(number);
        if (i32::MIN as i64..=i32::MAX as i64).contains(&candidate) {
            assert!(value.is_int32(), "candidato {candidate}");
            assert_eq!(value.as_int32(), Some(candidate as i32));
        } else {
            assert!(value.is_double(), "candidato {candidate}");
            assert_eq!(value.to_bits(), number.to_bits());
        }
        assert_eq!(value.as_f64().expect("número").to_bits(), number.to_bits());
    }
}

#[test]
fn property_fractional_and_non_finite_values_stay_double() {
    for number in [
        0.5_f64,
        -0.5,
        1.25,
        -1.25,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::INFINITY,
        f64::NEG_INFINITY,
        2_147_483_648.0,
        -2_147_483_649.0,
        f64::MAX,
        f64::MIN,
    ] {
        let value = Value::from_f64(number);
        assert!(value.is_double(), "{number:?}");
        assert_eq!(value.to_bits(), number.to_bits());
        assert_eq!(value.as_f64().expect("número").to_bits(), number.to_bits());
        assert_eq!(value.kind(), ValueKind::Double);
    }
}

#[test]
fn property_from_bits_never_panics_and_stays_canonical() {
    let mut rng = SplitMix64(0xCAFE_F00D_1234_5678);
    let mut errors = 0usize;
    for _ in 0..iterations(250_000) {
        let bits = rng.next();
        match Value::from_bits(bits) {
            Ok(value) => {
                let canonical = value.to_bits();
                assert_eq!(Value::from_bits(canonical), Ok(value));
                assert_eq!(
                    Value::from_bits(canonical).expect("revalida").to_bits(),
                    canonical
                );
                assert!(matches!(
                    value.kind(),
                    ValueKind::Undefined
                        | ValueKind::Null
                        | ValueKind::Boolean
                        | ValueKind::Int32
                        | ValueKind::Double
                        | ValueKind::Empty
                        | ValueKind::Cell
                ));
                if value.is_double() {
                    assert_ne!(canonical & TAG_REGION_MASK, TAG_REGION_MASK);
                    if f64::from_bits(canonical).is_nan() {
                        assert_eq!(canonical, CANONICAL_NAN_BITS);
                    }
                } else {
                    assert_eq!(canonical & TAG_REGION_MASK, TAG_REGION_MASK);
                    assert_eq!(canonical & RESERVED_GAP_MASK, 0);
                    let tag = (canonical >> 48) & 7;
                    assert!(tag <= 6, "tag {tag}");
                }
                let _ = value.as_f64();
            }
            Err(_) => errors += 1,
        }
    }
    // Padrões aleatórios raramente caem na região de tags (1/8192); fora do
    // Miri o gerador determinístico percorre amostras suficientes para
    // exercitar também o ramo de erro. Sob Miri o teste dedicado de padrões
    // malformados cobre esse ramo.
    if !cfg!(miri) {
        assert!(errors > 0);
    }
}

#[test]
fn property_malformed_tag_encodings_are_rejected() {
    let mut rng = SplitMix64(0xA5A5_5A5A_0F0F_F0F0);
    let payloads = [0u64, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];
    for tag in 0u64..8 {
        for &payload in &payloads {
            let base = TAG_REGION_MASK | (tag << 48) | payload;
            let decoded = Value::from_bits(base);
            match tag {
                0..=4 => {
                    if payload == 0 {
                        assert!(decoded.is_ok());
                    } else {
                        assert_eq!(decoded, Err(ValueError::InvalidPayload));
                    }
                }
                5 => {
                    assert!(decoded.is_ok());
                    assert_eq!(decoded.expect("int32").kind(), ValueKind::Int32);
                }
                6 => {
                    if payload == 0 {
                        assert_eq!(decoded, Err(ValueError::InvalidPayload));
                    } else {
                        let cell = decoded.expect("célula").as_cell().expect("célula");
                        assert_eq!(u64::from(cell.get()), payload);
                    }
                }
                7 => assert_eq!(decoded, Err(ValueError::InvalidTag(7))),
                _ => unreachable!("tag de 3 bits"),
            }
        }
        for _ in 0..64 {
            let gap = (rng.next() & 0xFFFF) << 32;
            if gap == 0 {
                continue;
            }
            let payload = rng.next() & 0xFFFF_FFFF;
            let bits = TAG_REGION_MASK | (tag << 48) | gap | payload;
            assert_eq!(Value::from_bits(bits), Err(ValueError::ReservedBitsSet));
        }
    }
}

#[test]
fn property_cell_ids_round_trip() {
    let mut rng = SplitMix64(0x1357_9BDF_2468_ACE0);
    for _ in 0..iterations(50_000) {
        let raw = rng.next() as u32;
        let Some(cell) = CellId::new(raw) else {
            assert_eq!(raw, 0);
            continue;
        };
        let value = Value::from_cell(cell);
        assert!(value.is_cell());
        assert_eq!(value.as_cell(), Some(cell));
        assert_eq!(Value::from_bits(value.to_bits()), Ok(value));
        assert_eq!(value.to_bits() & RESERVED_GAP_MASK, 0);
        assert_eq!(value.as_f64(), Err(ValueError::NotANumber));
    }
}
