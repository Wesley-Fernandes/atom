use std::collections::HashMap;
use std::path::Path;

/// Cache de bytecode em disco (RT-07), chaveado por hash do código-fonte e versão.
pub struct BytecodeCache {
    entries: HashMap<String, Vec<u8>>,
    cache_dir: Option<std::path::PathBuf>,
}

const CACHE_MAGIC: &[u8; 4] = b"ATMC";
const CACHE_VERSION: u32 = 1;

impl BytecodeCache {
    pub fn new(cache_dir: Option<std::path::PathBuf>) -> Self {
        Self {
            entries: HashMap::new(),
            cache_dir,
        }
    }

    pub fn hash_source(source: &str) -> String {
        // FNV-1a 64-bit determinístico
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in source.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    pub fn get(&self, key: &str, source: &str) -> Option<Vec<u8>> {
        let expected_hash = Self::hash_source(source);
        if let Some(bytes) = self.entries.get(key) {
            if Self::validate_blob(bytes, &expected_hash) {
                return Some(bytes[24..].to_vec());
            }
        }
        if let Some(ref dir) = self.cache_dir {
            let file = dir.join(format!("{}.atmc", Self::sanitize_key(key)));
            if let Ok(bytes) = std::fs::read(&file) {
                if Self::validate_blob(&bytes, &expected_hash) {
                    return Some(bytes[24..].to_vec());
                }
                // Cache inválido/corrompido é descartado.
                let _ = std::fs::remove_file(&file);
            }
        }
        None
    }

    pub fn put(&mut self, key: &str, source: &str, payload: &[u8]) {
        let hash = Self::hash_source(source);
        let mut blob = Vec::with_capacity(24 + payload.len());
        blob.extend_from_slice(CACHE_MAGIC);
        blob.extend_from_slice(&CACHE_VERSION.to_le_bytes());
        blob.extend_from_slice(hash.as_bytes());
        blob.extend_from_slice(payload);
        self.entries.insert(key.to_string(), blob.clone());
        if let Some(ref dir) = self.cache_dir {
            if std::fs::create_dir_all(dir).is_ok() {
                let file = dir.join(format!("{}.atmc", Self::sanitize_key(key)));
                let _ = std::fs::write(file, &blob);
            }
        }
    }

    fn validate_blob(blob: &[u8], expected_hash: &str) -> bool {
        if blob.len() < 24 {
            return false;
        }
        if &blob[0..4] != CACHE_MAGIC {
            return false;
        }
        let ver = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]);
        if ver != CACHE_VERSION {
            return false;
        }
        &blob[8..24] == expected_hash.as_bytes()
    }

    fn sanitize_key(key: &str) -> String {
        Self::hash_source(key)
    }

    pub fn invalidate_file(&mut self, path: &Path) {
        let k = path.to_string_lossy().to_string();
        self.entries.remove(&k);
    }
}
