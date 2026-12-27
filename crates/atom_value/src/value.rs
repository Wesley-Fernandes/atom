use std::fmt;

use crate::CellId;

/// Região reservada a tags: NaN quieto negativo (sinal 1, expoente todo 1,
/// bit quieto 1), com os 13 bits mais significativos em `1`.
pub(crate) const TAG_REGION_MASK: u64 = 0xFFF8_0000_0000_0000;
/// Posição da tag de 3 bits (bits 50..48).
const TAG_SHIFT: u32 = 48;
/// Máscara dos 3 bits de tag.
pub(crate) const TAG_MASK: u64 = 0x0007_0000_0000_0000;
/// Payload de 32 bits (bits 31..0).
pub(crate) const PAYLOAD_MASK: u64 = 0x0000_0000_FFFF_FFFF;
/// Bits 47..32 precisam ser zero em qualquer valor tagueado.
pub(crate) const RESERVED_GAP_MASK: u64 = 0x0000_FFFF_0000_0000;
/// Único NaN numérico produzido pelo motor: NaN quieto canônico positivo.
pub(crate) const CANONICAL_NAN_BITS: u64 = 0x7FF8_0000_0000_0000;

pub(crate) const TAG_UNDEFINED: u64 = 0;
pub(crate) const TAG_NULL: u64 = 1;
pub(crate) const TAG_FALSE: u64 = 2;
pub(crate) const TAG_TRUE: u64 = 3;
pub(crate) const TAG_EMPTY: u64 = 4;
pub(crate) const TAG_INT32: u64 = 5;
pub(crate) const TAG_CELL: u64 = 6;

/// Classe de um [`Value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueKind {
    Undefined,
    Null,
    Boolean,
    Int32,
    Double,
    Empty,
    Cell,
}

/// Erro de decodificação ou de conversão de um [`Value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueError {
    /// O valor não representa um número.
    NotANumber,
    /// Tag desconhecida na região reservada (a tag 7 é reservada).
    InvalidTag(u8),
    /// Bits 47..32 de um valor tagueado não são zero.
    ReservedBitsSet,
    /// Imediato com payload não zero ou `CellId` zero.
    InvalidPayload,
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber => f.write_str("valor não é um número"),
            Self::InvalidTag(tag) => write!(f, "tag reservada {tag} em Value"),
            Self::ReservedBitsSet => f.write_str("bits reservados não são zero em Value"),
            Self::InvalidPayload => f.write_str("payload inválido em Value"),
        }
    }
}

impl std::error::Error for ValueError {}

/// Valor JavaScript com NaN-boxing em um único `u64` (ADR 0001).
///
/// Todo padrão de bits fora da região de tags é um `f64` IEEE-754. Números
/// inteiros em `[-2^31, 2^31-1]` usam o imediato `int32` (exceto `-0.0`, que
/// permanece double para preservar o sinal). Qualquer NaN vira o NaN quieto
/// canônico positivo `0x7FF8_0000_0000_0000`. Tags ocupam bits 50..48 e o
/// payload os bits 31..0; os bits 47..32 são sempre zero.
///
/// `PartialEq`/`Eq`/`Hash` comparam a representação canônica de bits, não a
/// igualdade JavaScript (`===` ou `SameValueZero`); em particular `0` e `-0`
/// são valores distintos.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Value(u64);

impl Value {
    /// `undefined`.
    pub const UNDEFINED: Self = Self::immediate(TAG_UNDEFINED);
    /// `null`.
    pub const NULL: Self = Self::immediate(TAG_NULL);
    /// `false`.
    pub const FALSE: Self = Self::immediate(TAG_FALSE);
    /// `true`.
    pub const TRUE: Self = Self::immediate(TAG_TRUE);
    /// Buraco de array (`empty`).
    pub const EMPTY: Self = Self::immediate(TAG_EMPTY);

    const fn immediate(tag: u64) -> Self {
        Self(TAG_REGION_MASK | (tag << TAG_SHIFT))
    }

    #[inline]
    const fn is_tagged_bits(bits: u64) -> bool {
        bits & TAG_REGION_MASK == TAG_REGION_MASK
    }

    /// Cria `undefined`.
    pub const fn undefined() -> Self {
        Self::UNDEFINED
    }

    /// Cria `null`.
    pub const fn null() -> Self {
        Self::NULL
    }

    /// Cria o buraco de array (`empty`).
    pub const fn empty() -> Self {
        Self::EMPTY
    }

    /// Cria um booleano.
    #[inline]
    pub const fn from_bool(value: bool) -> Self {
        if value { Self::TRUE } else { Self::FALSE }
    }

    /// Cria um imediato `int32`.
    #[inline]
    pub const fn from_i32(value: i32) -> Self {
        Self(Self::immediate(TAG_INT32).0 | value as u32 as u64)
    }

    /// Cria uma referência a célula do heap.
    #[inline]
    pub const fn from_cell(cell: CellId) -> Self {
        Self(Self::immediate(TAG_CELL).0 | cell.get() as u64)
    }

    /// Converte um `f64` para `Value` de forma canônica.
    ///
    /// NaNs viram o NaN quieto canônico positivo; `-0.0` é preservado como
    /// double; inteiros exatos em `[-2^31, 2^31-1]` viram `int32`; os demais
    /// valores guardam os bits IEEE-754 originais.
    #[inline]
    pub fn from_f64(value: f64) -> Self {
        if value.is_nan() {
            return Self(CANONICAL_NAN_BITS);
        }
        if value == 0.0 {
            if value.is_sign_positive() {
                return Self::from_i32(0);
            }
            return Self(value.to_bits());
        }
        if value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) && value.fract() == 0.0 {
            return Self::from_i32(value as i32);
        }
        Self(value.to_bits())
    }

    /// Decodifica bits crus aplicando a canonicalização de [`Value::from_f64`]
    /// fora da região de tags.
    ///
    /// Padrões na região de tags são aceitos somente se codificarem um
    /// imediato canônico ou um `CellId` diferente de zero; bits reservados,
    /// payload inválido ou tag 7 retornam erro em vez de virar NaN.
    pub fn from_bits(bits: u64) -> Result<Self, ValueError> {
        if !Self::is_tagged_bits(bits) {
            return Ok(Self::from_f64(f64::from_bits(bits)));
        }
        if bits & RESERVED_GAP_MASK != 0 {
            return Err(ValueError::ReservedBitsSet);
        }
        let tag = (bits & TAG_MASK) >> TAG_SHIFT;
        let payload = bits & PAYLOAD_MASK;
        match tag {
            TAG_UNDEFINED | TAG_NULL | TAG_FALSE | TAG_TRUE | TAG_EMPTY => {
                if payload == 0 {
                    Ok(Self(bits))
                } else {
                    Err(ValueError::InvalidPayload)
                }
            }
            TAG_INT32 => Ok(Self(bits)),
            TAG_CELL => {
                if payload == 0 {
                    Err(ValueError::InvalidPayload)
                } else {
                    Ok(Self(bits))
                }
            }
            _ => Err(ValueError::InvalidTag(tag as u8)),
        }
    }

    /// Retorna os bits canônicos do valor.
    pub const fn to_bits(self) -> u64 {
        self.0
    }

    #[inline]
    const fn tag(self) -> Option<u64> {
        if !Self::is_tagged_bits(self.0) || self.0 & RESERVED_GAP_MASK != 0 {
            return None;
        }
        Some((self.0 & TAG_MASK) >> TAG_SHIFT)
    }

    /// Classifica o valor.
    pub fn kind(self) -> ValueKind {
        if !Self::is_tagged_bits(self.0) {
            return ValueKind::Double;
        }
        match self.tag() {
            Some(TAG_UNDEFINED) => ValueKind::Undefined,
            Some(TAG_NULL) => ValueKind::Null,
            Some(TAG_FALSE) | Some(TAG_TRUE) => ValueKind::Boolean,
            Some(TAG_EMPTY) => ValueKind::Empty,
            Some(TAG_INT32) => ValueKind::Int32,
            Some(TAG_CELL) => ValueKind::Cell,
            _ => unreachable!("Value só é construído com codificação canônica válida"),
        }
    }

    /// Retorna `true` se o valor é `undefined`.
    #[inline]
    pub const fn is_undefined(self) -> bool {
        self.0 == Self::UNDEFINED.0
    }

    /// Retorna `true` se o valor é `null`.
    #[inline]
    pub const fn is_null(self) -> bool {
        self.0 == Self::NULL.0
    }

    /// Retorna `true` se o valor é booleano.
    #[inline]
    pub const fn is_boolean(self) -> bool {
        self.0 == Self::TRUE.0 || self.0 == Self::FALSE.0
    }

    /// Retorna `true` se o valor é o buraco de array (`empty`).
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == Self::EMPTY.0
    }

    /// Retorna `true` se o valor é um imediato `int32`.
    #[inline]
    pub const fn is_int32(self) -> bool {
        matches!(self.tag(), Some(TAG_INT32))
    }

    /// Retorna `true` se o valor é um double (inclusive `-0.0` e NaN).
    #[inline]
    pub const fn is_double(self) -> bool {
        !Self::is_tagged_bits(self.0)
    }

    /// Retorna `true` se o valor é numérico (`int32` ou double).
    #[inline]
    pub const fn is_number(self) -> bool {
        self.is_int32() || self.is_double()
    }

    /// Retorna `true` se o valor referencia uma célula do heap.
    #[inline]
    pub const fn is_cell(self) -> bool {
        matches!(self.tag(), Some(TAG_CELL))
    }

    /// Retorna o booleano representado, se houver.
    #[inline]
    pub const fn as_bool(self) -> Option<bool> {
        if self.0 == Self::TRUE.0 {
            Some(true)
        } else if self.0 == Self::FALSE.0 {
            Some(false)
        } else {
            None
        }
    }

    /// Retorna o `int32` representado, se houver (não converte doubles).
    #[inline]
    pub const fn as_int32(self) -> Option<i32> {
        if self.is_int32() {
            Some((self.0 & PAYLOAD_MASK) as u32 as i32)
        } else {
            None
        }
    }

    /// Retorna a célula referenciada, se houver.
    #[inline]
    pub const fn as_cell(self) -> Option<CellId> {
        if self.is_cell() {
            CellId::new((self.0 & PAYLOAD_MASK) as u32)
        } else {
            None
        }
    }

    /// Converte um valor numérico para `f64`.
    ///
    /// Fora da região de tags os bits são interpretados como IEEE-754; um
    /// `int32` é convertido exatamente. Valores não numéricos e qualquer
    /// padrão tagueado desconhecido retornam erro (nunca um NaN silencioso).
    #[inline]
    pub fn as_f64(self) -> Result<f64, ValueError> {
        if !Self::is_tagged_bits(self.0) {
            return Ok(f64::from_bits(self.0));
        }
        if self.0 & RESERVED_GAP_MASK != 0 {
            return Err(ValueError::ReservedBitsSet);
        }
        match (self.0 & TAG_MASK) >> TAG_SHIFT {
            TAG_INT32 => Ok(f64::from((self.0 & PAYLOAD_MASK) as u32 as i32)),
            TAG_UNDEFINED | TAG_NULL | TAG_FALSE | TAG_TRUE | TAG_EMPTY => {
                if self.0 & PAYLOAD_MASK == 0 {
                    Err(ValueError::NotANumber)
                } else {
                    Err(ValueError::InvalidPayload)
                }
            }
            TAG_CELL => {
                if self.0 & PAYLOAD_MASK == 0 {
                    Err(ValueError::InvalidPayload)
                } else {
                    Err(ValueError::NotANumber)
                }
            }
            tag => Err(ValueError::InvalidTag(tag as u8)),
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(value) = self.as_bool() {
            return write!(f, "{value}");
        }
        if self.is_undefined() {
            return f.write_str("undefined");
        }
        if self.is_null() {
            return f.write_str("null");
        }
        if self.is_empty() {
            return f.write_str("<empty>");
        }
        if let Some(value) = self.as_int32() {
            return write!(f, "{value}");
        }
        if let Some(cell) = self.as_cell() {
            return write!(f, "cell({})", cell.get());
        }
        if let Ok(number) = self.as_f64() {
            return write!(f, "{number:?}");
        }
        write!(f, "invalid({:#018x})", self.0)
    }
}
