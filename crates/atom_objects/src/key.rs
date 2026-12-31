use std::borrow::Borrow;
use std::rc::Rc;

/// Chave de propriedade de objeto ou array, em unidades UTF-16.
///
/// A chave permanece em UTF-16 para preservar surrogates isolados e evitar
/// conversão para `String` do Rust dentro do motor (ADR 0001). O conteúdo fica
/// atrás de `Rc<[u16]>` para que clonar uma chave seja barato (sem alocar).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PropertyKey(Rc<[u16]>);

impl Borrow<[u16]> for PropertyKey {
    fn borrow(&self) -> &[u16] {
        &self.0
    }
}

impl PropertyKey {
    /// Cria uma chave a partir de unidades UTF-16.
    pub fn from_utf16(units: &[u16]) -> Self {
        Self(Rc::from(units))
    }

    /// Cria uma chave a partir de texto UTF-8 (útil em testes e bordas).
    pub fn from_utf8(value: &str) -> Self {
        Self(value.encode_utf16().collect::<Vec<u16>>().into())
    }

    /// Retorna as unidades UTF-16 da chave.
    pub fn as_utf16(&self) -> &[u16] {
        &self.0
    }

    /// Retorna o índice de array se a chave for uma string de índice canônica.
    ///
    /// Vale a regra ECMAScript: dígitos ASCII sem zero à esquerda, valor inteiro
    /// entre `0` e `2^32 - 2` (`"0"` é válido; `"01"`, `"-0"` e `"4294967295"`
    /// não são índices de array).
    pub fn array_index(&self) -> Option<u32> {
        let units: &[u16] = &self.0;
        if units.is_empty() {
            return None;
        }
        if units.len() > 1 && units[0] == u16::from(b'0') {
            return None;
        }
        let mut value = 0u64;
        for &unit in units {
            if !(0x30..=0x39).contains(&unit) {
                return None;
            }
            value = value.checked_mul(10)?.checked_add(u64::from(unit - 0x30))?;
            if value > 4_294_967_294 {
                return None;
            }
        }
        Some(value as u32)
    }
}
