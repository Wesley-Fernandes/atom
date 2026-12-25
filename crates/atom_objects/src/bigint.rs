/// Representação de `BigInt` no heap (sinal + magnitude little-endian em u32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BigIntData {
    /// `true` se estritamente negativo (`0n` tem `negative = false`).
    pub negative: bool,
    /// Magnitude em dígitos `u32` little-endian (sem zeros à esquerda; `0n` é vazio).
    pub digits: Vec<u32>,
}

impl BigIntData {
    pub fn zero() -> Self {
        Self {
            negative: false,
            digits: Vec::new(),
        }
    }

    pub fn from_parts(negative: bool, mut digits: Vec<u32>) -> Self {
        while digits.last() == Some(&0) {
            digits.pop();
        }
        let negative = if digits.is_empty() { false } else { negative };
        Self { negative, digits }
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }
}
