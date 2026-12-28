use atom_vm::{VmContext, VmError};

/// Instala ND-04 (`Buffer`) e ND-05 (`stream` + Web Streams).
pub fn install_nd04_05(ctx: &mut VmContext) -> Result<(), VmError> {
    ctx.register_global_fn("__atom_utf8_byte_length", 1, |host, _this, args| {
        let v = args.first().copied().unwrap_or(atom_vm::Value::UNDEFINED);
        let units = if let Some(u) = host.string_units(v) {
            u
        } else {
            let s = host.to_string(v)?;
            host.string_units(s).unwrap_or_default()
        };
        let mut len = 0usize;
        let mut i = 0usize;
        while i < units.len() {
            let u = units[i];
            if u < 0x80 {
                len += 1;
            } else if u < 0x800 {
                len += 2;
            } else if (0xD800..=0xDBFF).contains(&u)
                && i + 1 < units.len()
                && (0xDC00..=0xDFFF).contains(&units[i + 1])
            {
                len += 4;
                i += 1;
            } else {
                len += 3;
            }
            i += 1;
        }
        Ok(atom_vm::Value::from_f64(len as f64))
    })?;
    ctx.register_global_fn("__atom_utf8_encode_bytes", 1, |host, _this, args| {
        let v = args.first().copied().unwrap_or(atom_vm::Value::UNDEFINED);
        let units = if let Some(u) = host.string_units(v) {
            u
        } else {
            let s = host.to_string(v)?;
            host.string_units(s).unwrap_or_default()
        };
        let mut bytes: Vec<u8> = Vec::with_capacity(units.len());
        let mut i = 0usize;
        while i < units.len() {
            let u = units[i];
            if u < 0x80 {
                bytes.push(u as u8);
            } else if u < 0x800 {
                bytes.push((0xc0 | (u >> 6)) as u8);
                bytes.push((0x80 | (u & 0x3f)) as u8);
            } else if (0xD800..=0xDBFF).contains(&u)
                && i + 1 < units.len()
                && (0xDC00..=0xDFFF).contains(&units[i + 1])
            {
                let lo = units[i + 1];
                let cp = 0x1_0000u32 + ((u32::from(u - 0xD800)) << 10) + u32::from(lo - 0xDC00);
                bytes.push((0xf0 | (cp >> 18)) as u8);
                bytes.push((0x80 | ((cp >> 12) & 0x3f)) as u8);
                bytes.push((0x80 | ((cp >> 6) & 0x3f)) as u8);
                bytes.push((0x80 | (cp & 0x3f)) as u8);
                i += 1;
            } else {
                let cp = if (0xD800..=0xDFFF).contains(&u) {
                    0xFFFDu32
                } else {
                    u32::from(u)
                };
                bytes.push((0xe0 | (cp >> 12)) as u8);
                bytes.push((0x80 | ((cp >> 6) & 0x3f)) as u8);
                bytes.push((0x80 | (cp & 0x3f)) as u8);
            }
            i += 1;
        }
        let arr = host.alloc_array(bytes.len())?;
        let guard = host.roots().pin(arr);
        for (idx, &b) in bytes.iter().enumerate() {
            atom_objects::array_set(
                host.heap_mut(),
                arr,
                idx as u32,
                atom_vm::Value::from_i32(i32::from(b)),
            )
            .map_err(atom_vm::HostError::from)?;
        }
        drop(guard);
        Ok(arr)
    })?;
    ctx.register_global_fn("__atom_utf8_decode_bytes", 1, |host, _this, args| {
        let v = args.first().copied().unwrap_or(atom_vm::Value::UNDEFINED);
        let mut bytes: Vec<u8> = Vec::new();
        if let Some(len) = atom_objects::array_length(host.heap(), v) {
            bytes.reserve(len as usize);
            for idx in 0..len {
                let b = atom_objects::array_get(host.heap(), v, idx)
                    .and_then(|x| x.as_f64().ok())
                    .map(|n| n as i64 as u8)
                    .unwrap_or(0);
                bytes.push(b);
            }
        }
        let units: Vec<u16> = String::from_utf8_lossy(&bytes).encode_utf16().collect();
        host.intern_utf16(&units)
    })?;
    ctx.eval_script(
        r#"
        function __hexEncode(bytes) {
            let out = "";
            for (let i = 0; i < bytes.length; i++) {
                out += bytes[i].toString(16).padStart(2, "0");
            }
            return out;
        }
        function __hexDecode(str) {
            const n = str.length >> 1;
            const out = new Array(n);
            for (let i = 0; i < n; i++) {
                const hi = str.charCodeAt(i * 2);
                const lo = str.charCodeAt(i * 2 + 1);
                const h = hi <= 57 ? hi - 48 : (hi | 32) - 87;
                const l = lo <= 57 ? lo - 48 : (lo | 32) - 87;
                out[i] = ((h << 4) | l) & 0xff;
            }
            return out;
        }
        const __B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        function __b64Encode(bytes) {
            let out = "";
            for (let i = 0; i < bytes.length; i += 3) {
                const b0 = bytes[i];
                const b1 = i + 1 < bytes.length ? bytes[i + 1] : 0;
                const b2 = i + 2 < bytes.length ? bytes[i + 2] : 0;
                const n = (b0 << 16) | (b1 << 8) | b2;
                out += __B64[(n >> 18) & 63] + __B64[(n >> 12) & 63];
                out += i + 1 < bytes.length ? __B64[(n >> 6) & 63] : "=";
                out += i + 2 < bytes.length ? __B64[n & 63] : "=";
            }
            return out;
        }
        function __b64Decode(str) {
            const clean = str.replace("=", "").replace("=", "");
            const out = [];
            for (let i = 0; i < clean.length; i += 4) {
                const c0 = __B64.indexOf(clean[i]);
                const c1 = __B64.indexOf(clean[i + 1]);
                const c2 = i + 2 < clean.length ? __B64.indexOf(clean[i + 2]) : -1;
                const c3 = i + 3 < clean.length ? __B64.indexOf(clean[i + 3]) : -1;
                out.push((c0 << 2) | (c1 >> 4));
                if (c2 >= 0) out.push(((c1 & 15) << 4) | (c2 >> 2));
                if (c3 >= 0) out.push(((c2 & 3) << 6) | c3);
            }
            return out;
        }
        function __utf8Encode(str) {
            const bytes = new Array(str.length);
            let n = 0;
            for (let i = 0; i < str.length; i++) {
                let cp = str.charCodeAt(i);
                if (cp < 0x80) {
                    bytes[n++] = cp;
                } else if (cp < 0x800) {
                    bytes[n++] = 0xc0 | (cp >> 6);
                    bytes[n++] = 0x80 | (cp & 0x3f);
                } else if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < str.length) {
                    const lo = str.charCodeAt(++i);
                    cp = 0x10000 + (((cp - 0xd800) << 10) | (lo - 0xdc00));
                    bytes[n++] = 0xf0 | (cp >> 18);
                    bytes[n++] = 0x80 | ((cp >> 12) & 0x3f);
                    bytes[n++] = 0x80 | ((cp >> 6) & 0x3f);
                    bytes[n++] = 0x80 | (cp & 0x3f);
                } else {
                    bytes[n++] = 0xe0 | (cp >> 12);
                    bytes[n++] = 0x80 | ((cp >> 6) & 0x3f);
                    bytes[n++] = 0x80 | (cp & 0x3f);
                }
            }
            bytes.length = n;
            return bytes;
        }
        function __utf8Decode(bytes) {
            if (bytes.length === 0) return "";
            let ascii = true;
            for (let i = 0; i < bytes.length; i++) {
                if (bytes[i] > 127) { ascii = false; break; }
            }
            if (ascii && bytes.length <= 4096) return String.fromCharCode.apply(null, bytes);
            let out = "";
            let chunk = [];
            let cn = 0;
            for (let i = 0; i < bytes.length;) {
                const b0 = bytes[i++];
                if (b0 < 0x80) { chunk[cn++] = b0; }
                else if (b0 < 0xe0) {
                    const b1 = bytes[i++] & 0x3f;
                    chunk[cn++] = ((b0 & 0x1f) << 6) | b1;
                } else if (b0 < 0xf0) {
                    const b1 = bytes[i++] & 0x3f, b2 = bytes[i++] & 0x3f;
                    chunk[cn++] = ((b0 & 0x0f) << 12) | (b1 << 6) | b2;
                } else {
                    const b1 = bytes[i++] & 0x3f, b2 = bytes[i++] & 0x3f, b3 = bytes[i++] & 0x3f;
                    const cp = (((b0 & 0x07) << 18) | (b1 << 12) | (b2 << 6) | b3) - 0x10000;
                    chunk[cn++] = 0xd800 + (cp >> 10);
                    chunk[cn++] = 0xdc00 + (cp & 0x3ff);
                }
                if (cn >= 2048) {
                    out += String.fromCharCode.apply(null, chunk);
                    chunk = [];
                    cn = 0;
                }
            }
            if (cn > 0) out += String.fromCharCode.apply(null, chunk);
            return out;
        }

        class Buffer {
            constructor(value, byteOffset, length) {
                let bytes;
                if (value instanceof ArrayBuffer) {
                    const offset = typeof byteOffset === "number" ? byteOffset : 0;
                    const count = typeof length === "number" ? length : value.byteLength - offset;
                    bytes = Array.from(new Uint8Array(value, offset, count));
                } else if (typeof value === "number") {
                    const n = Math.max(0, value | 0);
                    bytes = new Array(n);
                    for (let i = 0; i < n; i++) { bytes[i] = 0; this[i] = 0; }
                    this._bytes = bytes;
                    this.length = n;
                    return;
                } else if (value instanceof Uint8Array || Array.isArray(value)) {
                    const n = value.length;
                    bytes = new Array(n);
                    for (let i = 0; i < n; i++) {
                        const b = value[i] & 0xff;
                        bytes[i] = b;
                        this[i] = b;
                    }
                    this._bytes = bytes;
                    this.length = n;
                    return;
                } else if (value instanceof Buffer) {
                    const n = value.length;
                    bytes = new Array(n);
                    for (let i = 0; i < n; i++) {
                        const b = value[i];
                        bytes[i] = b;
                        this[i] = b;
                    }
                    this._bytes = bytes;
                    this.length = n;
                    return;
                } else {
                    bytes = [];
                }
                this._bytes = bytes;
                this.length = bytes.length;
                for (let i = 0; i < bytes.length; i++) this[i] = bytes[i];
            }
            get buffer() { return new Uint8Array(Array.from(this)).buffer; }
            get byteOffset() { return 0; }
            static isBuffer(obj) { return obj instanceof Buffer; }
            static alloc(size, fill) {
                const n = Math.max(0, size | 0);
                const f = typeof fill === "number" ? (fill & 0xff) : 0;
                const bytes = new Array(n);
                for (let i = 0; i < n; i++) bytes[i] = f;
                return new Buffer(bytes);
            }
            static allocUnsafe(size) { return Buffer.alloc(size, 0); }
            static allocUnsafeSlow(size) { return Buffer.alloc(size, 0); }
            static from(value, encoding, length) {
                if (value instanceof ArrayBuffer) return new Buffer(value, encoding || 0, length);
                if (value instanceof Uint8Array || value instanceof Buffer) return new Buffer(value);
                if (Array.isArray(value)) return new Buffer(value);
                if (typeof value === "string") {
                    const enc = (encoding || "utf8").toLowerCase();
                    if (enc === "hex") return new Buffer(__hexDecode(value));
                    if (enc === "base64") return new Buffer(__b64Decode(value));
                    if (enc === "latin1" || enc === "binary") {
                        const a = new Array(value.length);
                        for (let i = 0; i < value.length; i++) a[i] = value.charCodeAt(i) & 0xff;
                        return new Buffer(a);
                    }
                    return new Buffer(__atom_utf8_encode_bytes(value));
                }
                return new Buffer(0);
            }
            static concat(list, totalLength) {
                const out = [];
                for (const b of list) {
                    if (!b || typeof b.length !== "number") continue;
                    for (let i = 0; i < b.length; i++) out.push(b[i]);
                }
                const length = typeof totalLength === "number" ? Math.max(0, totalLength | 0) : out.length;
                const result = new Buffer(length);
                for (let i = 0; i < Math.min(out.length, length); i++) result[i] = out[i];
                return result;
            }
            static byteLength(str, encoding) {
                if (typeof str === "string") {
                    const enc = (encoding || "utf8").toLowerCase();
                    if (enc === "utf8" || enc === "utf-8") return __atom_utf8_byte_length(str);
                    if (enc === "latin1" || enc === "binary" || enc === "ascii") return str.length;
                    if (enc === "hex") return str.length >> 1;
                    if (enc === "base64") {
                        let pad = 0;
                        if (str.length > 0 && str[str.length - 1] === "=") pad++;
                        if (str.length > 1 && str[str.length - 2] === "=") pad++;
                        return Math.floor((str.length * 3) / 4) - pad;
                    }
                    return __atom_utf8_byte_length(str);
                }
                if (str && typeof str.length === "number") return str.length;
                return __atom_utf8_byte_length(String(str));
            }
            toString(encoding, start, end) {
                const from = start === undefined ? 0 : start;
                const to = end === undefined ? this.length : end;
                const slice = Array.from(this).slice(from, to);
                let enc = encoding === undefined || encoding === null ? "utf8" : (typeof encoding === "string" ? encoding : String(encoding));
                if (enc !== "utf8" && enc !== "UTF-8" && enc !== "utf-8") enc = enc.toLowerCase();
                if (enc === "hex") return __hexEncode(slice);
                if (enc === "base64") return __b64Encode(slice);
                if (enc === "latin1" || enc === "binary") {
                    const chunk = new Array(slice.length);
                    for (let i = 0; i < slice.length; i++) chunk[i] = slice[i] & 0xff;
                    return String.fromCharCode.apply(null, chunk);
                }
                return __atom_utf8_decode_bytes(slice);
            }
            slice(start, end) { return new Buffer(Array.from(this).slice(start, end)); }
            subarray(start, end) { return this.slice(start, end); }
            set(source, offset) {
                const start = offset || 0;
                for (let i = 0; i < source.length && start + i < this.length; i++) {
                    this[start + i] = source[i] & 0xff;
                }
            }
            equals(other) {
                if (!(other instanceof Buffer) || other.length !== this.length) return false;
                for (let i = 0; i < this.length; i++) if (this[i] !== other[i]) return false;
                return true;
            }
            copy(target, targetStart, sourceStart, sourceEnd) {
                const ts = targetStart || 0;
                const ss = sourceStart || 0;
                const se = sourceEnd === undefined ? this.length : sourceEnd;
                let copied = 0;
                for (let i = ss; i < se && ts + copied < target.length; i++) {
                    target[ts + copied] = this[i];
                    copied++;
                }
                return copied;
            }
            readUInt8(offset) { return this[offset || 0]; }
            writeUInt8(val, offset) { const o = offset || 0; this[o] = val & 0xff; return o + 1; }
            readUInt16BE(offset) { const o = offset || 0; return (this[o] << 8) | this[o + 1]; }
            writeUInt16BE(val, offset) { const o = offset || 0; this[o] = (val >>> 8) & 0xff; this[o + 1] = val & 0xff; return o + 2; }
            readUInt32BE(offset) {
                const o = offset || 0;
                return ((this[o] << 24) | (this[o + 1] << 16) | (this[o + 2] << 8) | this[o + 3]) >>> 0;
            }
            writeUInt32BE(val, offset) { const o = offset || 0; this[o] = (val >>> 24) & 0xff; this[o + 1] = (val >>> 16) & 0xff; this[o + 2] = (val >>> 8) & 0xff; this[o + 3] = val & 0xff; return o + 4; }
        }
        Object.defineProperty(Buffer, Symbol.species, { value: Buffer });
        globalThis.Buffer = Buffer;
        globalThis.__nodeModules.buffer = { Buffer };

        // ND-05: Node streams + Web Streams
        const EventEmitter = globalThis.__nodeModules.events;
        class Stream extends EventEmitter {
            pipe(dest) {
                this.on("data", (chunk) => {
                    const ok = dest.write(chunk);
                    if (ok === false && typeof this.pause === "function") this.pause();
                });
                dest.on("drain", () => { if (typeof this.resume === "function") this.resume(); });
                this.on("end", () => { if (typeof dest.end === "function") dest.end(); });
                return dest;
            }
        }
        class Readable extends Stream {
            constructor(opts) {
                super();
                this._buf = [];
                this._paused = false;
                this._ended = false;
                this._readFn = opts && opts.read;
            }
            push(chunk) {
                if (chunk === null) {
                    this._ended = true;
                    this.emit("end");
                    return false;
                }
                if (this._paused) { this._buf.push(chunk); return false; }
                this.emit("data", chunk);
                return true;
            }
            pause() { this._paused = true; return this; }
            resume() {
                this._paused = false;
                while (!this._paused && this._buf.length > 0) this.emit("data", this._buf.shift());
                return this;
            }
        }
        class Writable extends Stream {
            constructor(opts) {
                super();
                this.highWaterMark = (opts && opts.highWaterMark) || 16384;
                this._buffered = 0;
                this._needDrain = false;
                this._writeFn = opts && opts.write;
                this.writableEnded = false;
            }
            write(chunk, cb) {
                const len = chunk && chunk.length ? chunk.length : 1;
                this._buffered += len;
                const canContinue = this._buffered < this.highWaterMark;
                if (!canContinue) this._needDrain = true;
                let finished = false;
                const finish = (error) => {
                    if (finished) return;
                    finished = true;
                    this._buffered = Math.max(0, this._buffered - len);
                    if (this._needDrain && this._buffered < this.highWaterMark) {
                        this._needDrain = false;
                        this.emit("drain");
                    }
                    if (error !== undefined && error !== null) this.emit("error", error);
                    if (typeof cb === "function") {
                        if (error === undefined || error === null) cb();
                        else cb(error);
                    }
                };
                const write = typeof this._writeFn === "function" ? this._writeFn : this._write;
                if (typeof write === "function") {
                    try { write.call(this, chunk, "utf8", finish); }
                    catch (error) { finish(error); }
                } else finish();
                return canContinue;
            }
            end(chunk, cb) {
                if (chunk !== undefined) this.write(chunk);
                this.writableEnded = true;
                this.emit("finish");
                if (typeof cb === "function") cb();
                return this;
            }
        }
        class PassThrough extends Writable {
            write(chunk, cb) {
                this.emit("data", chunk);
                return super.write(chunk, cb);
            }
            end(chunk, cb) {
                super.end(chunk, cb);
                this.emit("end");
                return this;
            }
        }
        class Transform extends PassThrough {
            constructor(opts) {
                super(opts);
                this._transformFn = opts && opts.transform;
            }
            push(chunk) {
                if (chunk === null) this.emit("end");
                else this.emit("data", chunk);
                return true;
            }
            write(chunk, cb) {
                if (typeof this._transformFn === "function") {
                    this._transformFn(chunk, "utf8", (err, out) => {
                        if (out !== undefined) this.emit("data", out);
                        if (typeof cb === "function") cb(err);
                    });
                    return true;
                }
                return super.write(chunk, cb);
            }
        }
        function pipeline(...streams) {
            const cb = typeof streams[streams.length - 1] === "function" ? streams.pop() : () => {};
            let cur = streams[0];
            for (let i = 1; i < streams.length; i++) cur = cur.pipe(streams[i]);
            cur.on("finish", () => cb(null));
            cur.on("error", (e) => cb(e));
            return cur;
        }
        Stream.Stream = Stream;
        Stream.Readable = Readable;
        Stream.Writable = Writable;
        Stream.Duplex = Transform;
        Stream.Transform = Transform;
        Stream.PassThrough = PassThrough;
        Stream.pipeline = pipeline;
        globalThis.__nodeModules.stream = Stream;

        class ReadableStream {
            constructor(source) {
                this._chunks = [];
                this._closed = false;
                const controller = {
                    enqueue: (c) => this._chunks.push(c),
                    close: () => { this._closed = true; },
                };
                if (source && typeof source.start === "function") source.start(controller);
            }
            getReader() {
                return {
                    read: async () => {
                        if (this._chunks.length > 0) return { value: this._chunks.shift(), done: false };
                        return { value: undefined, done: true };
                    },
                };
            }
        }
        class WritableStream {
            constructor(sink) { this._sink = sink || {}; }
            getWriter() {
                return {
                    write: async (chunk) => { if (this._sink.write) await this._sink.write(chunk); },
                    close: async () => { if (this._sink.close) await this._sink.close(); },
                };
            }
        }
        class TransformStream {
            constructor() {
                const chunks = [];
                this.readable = new ReadableStream({ start() {} });
                this.writable = new WritableStream({ write: (c) => { chunks.push(c); this.readable._chunks.push(c); } });
            }
        }
        globalThis.ReadableStream = ReadableStream;
        globalThis.WritableStream = WritableStream;
        globalThis.TransformStream = TransformStream;
        globalThis.__nodeModules["stream/web"] = { ReadableStream, WritableStream, TransformStream };
        "#,
    )?;
    Ok(())
}
