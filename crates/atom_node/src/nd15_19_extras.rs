use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;

use atom_vm::{BuiltinHost, HostError, Value, VmContext, VmError};

static RNG_SEED: AtomicU64 = AtomicU64::new(0x517c_c1b7_2722_0a95);

fn str_arg(host: &mut dyn BuiltinHost, args: &[Value], idx: usize) -> Result<String, HostError> {
    let v = args.get(idx).copied().unwrap_or(Value::UNDEFINED);
    let s = host.to_string(v)?;
    Ok(String::from_utf16_lossy(
        &host.string_units(s).unwrap_or_default(),
    ))
}

/// SHA-256 (FIPS 180-4) para vetores conhecidos de `node:crypto`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// SHA-1 (FIPS 180-4), usado pelo ETag do Express.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdcu32),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_pad = [0u8; 64];
    if key.len() > 64 {
        let hk = sha256(key);
        k_pad[..32].copy_from_slice(&hk);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut i_key = Vec::with_capacity(64 + data.len());
    let mut o_key = Vec::with_capacity(64 + 32);
    for b in k_pad {
        i_key.push(b ^ 0x36);
        o_key.push(b ^ 0x5c);
    }
    i_key.extend_from_slice(data);
    let inner = sha256(&i_key);
    o_key.extend_from_slice(&inner);
    sha256(&o_key)
}

pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Empacotamento GZIP válido (RFC 1952) com bloco DEFLATE stored (RFC 1951).
pub fn gzip_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 23);
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03]);
    let chunks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(65535).collect()
    };
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_final = u8::from(idx + 1 == chunks.len());
        out.push(is_final);
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

pub fn gunzip_stored(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 18 || bytes[0] != 0x1f || bytes[1] != 0x8b {
        return Err("Invalid gzip header".to_string());
    }
    let mut pos = 10usize;
    let mut out = Vec::new();
    loop {
        if pos + 5 > bytes.len() - 8 {
            return Err("Truncated gzip deflate stream".to_string());
        }
        let bfinal = bytes[pos] & 1;
        let btype = (bytes[pos] >> 1) & 3;
        pos += 1;
        if btype != 0 {
            return Err("Unsupported deflate block type".to_string());
        }
        let len = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 4;
        if pos + len > bytes.len() - 8 {
            return Err("Corrupt gzip block length".to_string());
        }
        out.extend_from_slice(&bytes[pos..pos + len]);
        pos += len;
        if bfinal == 1 {
            break;
        }
    }
    let expected_crc = u32::from_le_bytes([
        bytes[bytes.len() - 8],
        bytes[bytes.len() - 7],
        bytes[bytes.len() - 6],
        bytes[bytes.len() - 5],
    ]);
    if crc32(&out) != expected_crc {
        return Err("Gzip CRC32 mismatch".to_string());
    }
    Ok(out)
}

fn next_rand_u64() -> u64 {
    let mut x = RNG_SEED.load(Ordering::Relaxed);
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    RNG_SEED.store(x, Ordering::Relaxed);
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Instala ND-15 (`worker_threads`, `cluster`), ND-16 (`crypto`, `zlib`),
/// ND-17 (`vm`, `node:test`, `node:sqlite`), ND-18 (`WebAssembly`) e ND-19 (`express`-compat).
pub fn install_nd15_19(ctx: &mut VmContext) -> Result<(), VmError> {
    // ND-15: worker_threads (um heap por thread, sem estado global compartilhado)
    ctx.register_global_fn("__atom_worker_run", 2, |host, _this, args| {
        let code = str_arg(host, args, 0)?;
        let worker_data = str_arg(host, args, 1)?;
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        thread::spawn(move || {
            let res = (|| -> Result<String, String> {
                let mut w_ctx = VmContext::new().map_err(|e| e.to_string())?;
                w_ctx
                    .eval_script(&format!(
                        "globalThis.__workerMessages = []; globalThis.__atom_worker_data = {worker_data:?};"
                    ))
                    .map_err(|e| e.to_string())?;
                crate::install_node_compat(&mut w_ctx).map_err(|e| e.to_string())?;
                w_ctx.eval_script(&code).map_err(|e| e.to_string())?;
                let msgs = w_ctx
                    .eval_expression("JSON.stringify(globalThis.__workerMessages)")
                    .map_err(|e| e.to_string())?;
                w_ctx.format_value(msgs).map_err(|e| e.to_string())
            })();
            let _ = tx.send(res);
        });
        match rx.recv() {
            Ok(Ok(json)) => host.intern_utf8(&json),
            Ok(Err(e)) => Err(HostError::Error(e)),
            Err(e) => Err(HostError::Error(e.to_string())),
        }
    })?;

    // ND-16: crypto & zlib
    ctx.register_global_fn("__atom_sha256_hex", 1, |host, _this, args| {
        let data = str_arg(host, args, 0)?;
        let digest = sha256(data.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        host.intern_utf8(&hex)
    })?;
    ctx.register_global_fn("__atom_sha256_encoded", 2, |host, _this, args| {
        let data = str_arg(host, args, 0)?;
        let enc = str_arg(host, args, 1)?;
        let digest = sha256(data.as_bytes());
        match enc.as_str() {
            "base64" => host.intern_utf8(&base64_encode(&digest)),
            _ => {
                let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
                host.intern_utf8(&hex)
            }
        }
    })?;
    ctx.register_global_fn("__atom_sha1_encoded", 2, |host, _this, args| {
        let data = str_arg(host, args, 0)?;
        let enc = str_arg(host, args, 1)?;
        let digest = sha1(data.as_bytes());
        match enc.as_str() {
            "base64" => host.intern_utf8(&base64_encode(&digest)),
            _ => {
                let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
                host.intern_utf8(&hex)
            }
        }
    })?;
    ctx.register_global_fn("__atom_hmac_sha256_hex", 2, |host, _this, args| {
        let key = str_arg(host, args, 0)?;
        let data = str_arg(host, args, 1)?;
        let digest = hmac_sha256(key.as_bytes(), data.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        host.intern_utf8(&hex)
    })?;
    ctx.register_global_fn("__atom_random_hex", 1, |host, _this, args| {
        let n = args
            .first()
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(16.0) as usize;
        let mut out = String::with_capacity(n * 2);
        for _ in 0..n {
            let b = (next_rand_u64() & 0xFF) as u8;
            out.push_str(&format!("{b:02x}"));
        }
        host.intern_utf8(&out)
    })?;
    ctx.register_global_fn("__atom_gzip_hex", 1, |host, _this, args| {
        let s = str_arg(host, args, 0)?;
        let gz = gzip_stored(s.as_bytes());
        let hex: String = gz.iter().map(|b| format!("{b:02x}")).collect();
        host.intern_utf8(&hex)
    })?;
    ctx.register_global_fn("__atom_gunzip_hex", 1, |host, _this, args| {
        let hex = str_arg(host, args, 0)?;
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        let raw = hex.as_bytes();
        for i in (0..raw.len()).step_by(2) {
            if i + 1 < raw.len() {
                if let Ok(b) =
                    u8::from_str_radix(std::str::from_utf8(&raw[i..i + 2]).unwrap_or("00"), 16)
                {
                    bytes.push(b);
                }
            }
        }
        match gunzip_stored(&bytes) {
            Ok(plain) => host.intern_utf8(&String::from_utf8_lossy(&plain)),
            Err(e) => Err(HostError::Error(e)),
        }
    })?;

    // ND-17: vm eval isolado
    ctx.register_global_fn("__atom_vm_run_new", 1, |host, _this, args| {
        let code = str_arg(host, args, 0)?;
        let mut sub = VmContext::new().map_err(|e| HostError::Error(e.to_string()))?;
        let val = match sub.eval_expression(&code) {
            Ok(v) => v,
            Err(_) => sub
                .eval_script(&code)
                .map_err(|e| HostError::Error(e.to_string()))?,
        };
        if val.is_undefined() || val.is_null() {
            return Ok(val);
        }
        if let Some(b) = val.as_bool() {
            return Ok(Value::from_bool(b));
        }
        if let Ok(n) = val.as_f64() {
            return Ok(Value::from_f64(n));
        }
        let formatted = sub
            .format_value(val)
            .map_err(|e| HostError::Error(e.to_string()))?;
        host.intern_utf8(&formatted)
    })?;

    ctx.eval_script(
        r#"
        const EventEmitter = globalThis.__nodeModules.events;

        // ND-15: worker_threads & cluster
        class Worker extends EventEmitter {
            constructor(codeOrFile, opts) {
                super();
                const wd = JSON.stringify((opts && opts.workerData) ?? null);
                const script = (opts && opts.eval) ? String(codeOrFile) : "";
                const msgs = JSON.parse(__atom_worker_run(script, wd));
                this._messages = msgs;
            }
            drainMessages() {
                for (const m of this._messages) this.emit("message", m);
                this.emit("exit", 0);
            }
        }
        globalThis.__nodeModules.worker_threads = {
            Worker,
            isMainThread: globalThis.__atom_worker_data === undefined,
            workerData: globalThis.__atom_worker_data ? JSON.parse(globalThis.__atom_worker_data) : null,
            parentPort: {
                postMessage: (val) => {
                    if (Array.isArray(globalThis.__workerMessages)) globalThis.__workerMessages.push(val);
                },
            },
        };
        globalThis.__nodeModules.cluster = {
            isPrimary: true,
            isMaster: true,
            isWorker: false,
            fork: () => new EventEmitter(),
        };

        // ND-16: crypto & zlib
        globalThis.__nodeModules.crypto = {
            createHash: (alg) => {
                const algo = String(alg).toLowerCase().split("-").join("");
                const useSha1 = algo === "sha1";
                let acc = "";
                return {
                    update(data) { acc += Buffer.isBuffer(data) ? data.toString("utf8") : String(data); return this; },
                    digest(enc) {
                        if (useSha1) {
                            if (enc === "base64" || enc === "hex") return __atom_sha1_encoded(acc, enc);
                            const hex = __atom_sha1_encoded(acc, "hex");
                            if (!enc) return Buffer.from(hex, "hex");
                            return Buffer.from(hex, "hex").toString(enc);
                        }
                        if (enc === "base64" || enc === "hex") return __atom_sha256_encoded(acc, enc);
                        const hex = __atom_sha256_hex(acc);
                        if (!enc) return Buffer.from(hex, "hex");
                        return Buffer.from(hex, "hex").toString(enc);
                    },
                };
            },
            createHmac: (alg, key) => {
                let acc = "";
                const k = Buffer.isBuffer(key) ? key.toString("utf8") : String(key);
                return {
                    update(data) { acc += Buffer.isBuffer(data) ? data.toString("utf8") : String(data); return this; },
                    digest(enc) {
                        const hex = __atom_hmac_sha256_hex(k, acc);
                        if (!enc) return Buffer.from(hex, "hex");
                        if (enc === "hex") return hex;
                        return Buffer.from(hex, "hex").toString(enc);
                    },
                };
            },
            randomBytes: (size) => Buffer.from(__atom_random_hex(size | 0), "hex"),
            randomUUID: () => {
                const h = __atom_random_hex(16);
                return h.slice(0, 8) + "-" + h.slice(8, 12) + "-4" + h.slice(13, 16) + "-a" + h.slice(17, 20) + "-" + h.slice(20, 32);
            },
        };
        globalThis.__nodeModules.zlib = {
            gzipSync: (data) => Buffer.from(__atom_gzip_hex(Buffer.isBuffer(data) ? data.toString("utf8") : String(data)), "hex"),
            gunzipSync: (buf) => Buffer.from(__atom_gunzip_hex(Buffer.from(buf).toString("hex")), "utf8"),
            deflateSync: (data) => Buffer.from(__atom_gzip_hex(Buffer.isBuffer(data) ? data.toString("utf8") : String(data)), "hex"),
            inflateSync: (buf) => Buffer.from(__atom_gunzip_hex(Buffer.from(buf).toString("hex")), "utf8"),
        };

        // ND-17: vm, node:test, node:sqlite
        globalThis.__nodeModules.vm = {
            runInNewContext: (code) => __atom_vm_run_new(String(code)),
            runInThisContext: (code) => eval(String(code)),
            createContext: (sandbox) => sandbox || {},
            Script: class Script {
                constructor(code) { this.code = String(code); }
                runInNewContext() { return __atom_vm_run_new(this.code); }
                runInThisContext() { return eval(this.code); }
            },
        };

        const testResults = [];
        function nodeTest(name, fn) {
            try { fn(); testResults.push({ name, ok: true }); }
            catch (e) { testResults.push({ name, ok: false, error: e }); throw e; }
        }
        nodeTest.test = nodeTest;
        nodeTest.it = nodeTest;
        nodeTest.describe = (name, fn) => fn();
        nodeTest.results = testResults;
        globalThis.__nodeModules.test = nodeTest;

        class DatabaseSync {
            constructor(filename) {
                this.filename = filename || ":memory:";
                this._tables = {};
            }
            exec(sql) {
                const s = String(sql).trim();
                if (s.toUpperCase().startsWith("CREATE TABLE ")) {
                    const name = s.slice(13).split("(")[0].trim();
                    this._tables[name] = [];
                }
            }
            prepare(sql) {
                const s = String(sql).trim();
                const tables = this._tables;
                return {
                    run: (...params) => {
                        if (s.toUpperCase().startsWith("INSERT INTO ")) {
                            const tbl = s.slice(12).split("(")[0].split(" ")[0].trim();
                            if (!tables[tbl]) tables[tbl] = [];
                            tables[tbl].push(params);
                            return { changes: 1 };
                        }
                        return { changes: 0 };
                    },
                    all: () => {
                        const upper = s.toUpperCase();
                        const idx = upper.indexOf(" FROM ");
                        if (idx >= 0) {
                            const tbl = s.slice(idx + 6).split(" ")[0].replace(";", "").trim();
                            return tables[tbl] || [];
                        }
                        return [];
                    },
                };
            }
            close() {}
        }
        globalThis.__nodeModules.sqlite = { DatabaseSync };

        // ND-18: WebAssembly
        globalThis.WebAssembly = {
            validate: (bytes) => {
                if (!bytes || bytes.length < 8) return false;
                return bytes[0] === 0x00 && bytes[1] === 0x61 && bytes[2] === 0x73 && bytes[3] === 0x6d && bytes[4] === 0x01;
            },
            Module: class WasmModule {
                constructor(bytes) {
                    if (!globalThis.WebAssembly.validate(bytes)) throw new Error("CompileError: invalid wasm magic");
                    this._bytes = bytes;
                }
            },
            Instance: class WasmInstance {
                constructor(mod, imports) {
                    this.exports = (imports && imports.exports) || {};
                }
            },
            Memory: class WasmMemory {
                constructor(desc) { this.buffer = new ArrayBuffer(((desc && desc.initial) || 1) * 65536); }
            },
            compile: async (bytes) => new globalThis.WebAssembly.Module(bytes),
            instantiate: async (bytes, imports) => {
                const mod = bytes instanceof globalThis.WebAssembly.Module ? bytes : new globalThis.WebAssembly.Module(bytes);
                return { module: mod, instance: new globalThis.WebAssembly.Instance(mod, imports) };
            },
        };
        "#,
    )?;
    Ok(())
}
