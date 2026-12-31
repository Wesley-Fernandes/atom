use std::cell::RefCell;
use std::collections::HashMap;

/// Chave de propriedade de objeto ou array, identificada por um `u32` único.
///
/// O texto (em unidades UTF-16, para preservar surrogates isolados) fica em
/// uma tabela global por thread; comparar, copiar e usar chaves como chave de
/// `HashMap` vira comparação de inteiros. A API de texto continua existindo
/// para enumeração, `Reflect` e conversões.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PropertyKey(u32);

struct KeyTable {
    ids: HashMap<Box<[u16]>, u32>,
    units: Vec<Box<[u16]>>,
}

impl KeyTable {
    fn new() -> Self {
        Self {
            ids: HashMap::new(),
            units: Vec::new(),
        }
    }

    fn intern(&mut self, units: &[u16]) -> u32 {
        if let Some(id) = self.ids.get(units) {
            return *id;
        }
        let id = u32::try_from(self.units.len()).expect("tabela de chaves esgotada");
        let boxed: Box<[u16]> = Box::from(units);
        self.ids.insert(boxed.clone(), id);
        self.units.push(boxed);
        id
    }
}

thread_local! {
    static KEYS: RefCell<KeyTable> = RefCell::new(KeyTable::new());
}

impl PropertyKey {
    /// Cria (ou reutiliza) a chave de uma sequência de unidades UTF-16.
    pub fn from_utf16(units: &[u16]) -> Self {
        Self(KEYS.with(|table| table.borrow_mut().intern(units)))
    }

    /// Cria (ou reutiliza) a chave a partir de texto UTF-8.
    pub fn from_utf8(value: &str) -> Self {
        if value.is_ascii() {
            let units: Vec<u16> = value.bytes().map(u16::from).collect();
            return Self::from_utf16(&units);
        }
        let units: Vec<u16> = value.encode_utf16().collect();
        Self::from_utf16(&units)
    }

    /// Procura a chave sem criá-la; retorna `None` se o texto nunca foi visto.
    pub fn lookup_utf16(units: &[u16]) -> Option<Self> {
        KEYS.with(|table| table.borrow().ids.get(units).copied().map(Self))
    }

    /// Identificador numérico único da chave.
    #[inline]
    pub fn id(self) -> u32 {
        self.0
    }

    /// Chave a partir de um identificador já existente (para testes e
    /// reconstrução a partir de `id`).
    #[inline]
    pub fn from_id(id: u32) -> Option<Self> {
        KEYS.with(|table| {
            let table = table.borrow();
            if (id as usize) < table.units.len() {
                Some(Self(id))
            } else {
                None
            }
        })
    }

    /// Retorna as unidades UTF-16 da chave.
    pub fn as_utf16(&self) -> &[u16] {
        let (ptr, len) = KEYS.with(|table| {
            let table = table.borrow();
            let units = &table.units[self.0 as usize];
            (units.as_ptr(), units.len())
        });
        // O buffer fica em uma `Box<[u16]>` que nunca é removida nem movida;
        // `KEYS` só cresce e vive até o fim da thread.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }

    /// Retorna o índice de array se a chave for uma string de índice canônica.
    ///
    /// Vale a regra ECMAScript: dígitos ASCII sem zero à esquerda, valor inteiro
    /// entre `0` e `2^32 - 2` (`"0"` é válido; `"01"`, `"-0"` e `"4294967295"`
    /// não são índices de array).
    pub fn array_index(&self) -> Option<u32> {
        let units = self.as_utf16();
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
