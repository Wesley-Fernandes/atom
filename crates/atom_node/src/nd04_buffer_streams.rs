use atom_vm::{VmContext, VmError};

/// Instala ND-04 (`Buffer`) e ND-05 (`stream` + Web Streams).
pub fn install_nd04_05(ctx: &mut VmContext) -> Result<(), VmError> {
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
            const out = [];
            for (let i = 0; i + 1 < str.length; i += 2) {
                out.push(parseInt(str.slice(i, i + 2), 16) || 0);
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
            const bytes = [];
            for (let i = 0; i < str.length; i++) {
                let cp = str.charCodeAt(i);
                if (cp < 0x80) {
                    bytes.push(cp);
                } else if (cp < 0x800) {
                    bytes.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
                } else if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < str.length) {
                    const lo = str.charCodeAt(++i);
                    cp = 0x10000 + (((cp - 0xd800) << 10) | (lo - 0xdc00));
                    bytes.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
                } else {
                    bytes.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
                }
            }
            return bytes;
        }
        function __utf8Decode(bytes) {
            let out = "";
            for (let i = 0; i < bytes.length;) {
                const b0 = bytes[i++];
                if (b0 < 0x80) { out += String.fromCharCode(b0); }
                else if (b0 < 0xe0) {
                    const b1 = bytes[i++] & 0x3f;
                    out += String.fromCharCode(((b0 & 0x1f) << 6) | b1);
                } else if (b0 < 0xf0) {
                    const b1 = bytes[i++] & 0x3f, b2 = bytes[i++] & 0x3f;
                    out += String.fromCharCode(((b0 & 0x0f) << 12) | (b1 << 6) | b2);
                } else {
                    const b1 = bytes[i++] & 0x3f, b2 = bytes[i++] & 0x3f, b3 = bytes[i++] & 0x3f;
                    const cp = (((b0 & 0x07) << 18) | (b1 << 12) | (b2 << 6) | b3) - 0x10000;
                    out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
                }
            }
            return out;
        }

        class Buffer {
            constructor(arr) {
                this._bytes = Array.isArray(arr) ? arr.map((b) => b & 0xff) : [];
                this.length = this._bytes.length;
                for (let i = 0; i < this._bytes.length; i++) this[i] = this._bytes[i];
            }
            static isBuffer(obj) { return obj instanceof Buffer; }
            static alloc(size, fill) {
                const n = Math.max(0, size | 0);
                const f = typeof fill === "number" ? (fill & 0xff) : 0;
                const arr = new Array(n);
                for (let i = 0; i < n; i++) arr[i] = f;
                return new Buffer(arr);
            }
            static allocUnsafe(size) { return Buffer.alloc(size, 0); }
            static from(value, encoding) {
                if (value instanceof Buffer) return new Buffer([...value._bytes]);
                if (Array.isArray(value)) return new Buffer(value);
                if (typeof value === "string") {
                    const enc = (encoding || "utf8").toLowerCase();
                    if (enc === "hex") return new Buffer(__hexDecode(value));
                    if (enc === "base64") return new Buffer(__b64Decode(value));
                    if (enc === "latin1" || enc === "binary") {
                        const a = [];
                        for (let i = 0; i < value.length; i++) a.push(value.charCodeAt(i) & 0xff);
                        return new Buffer(a);
                    }
                    return new Buffer(__utf8Encode(value));
                }
                return new Buffer([]);
            }
            static concat(list, totalLength) {
                const out = [];
                for (const b of list) {
                    const bytes = b instanceof Buffer ? b._bytes : [];
                    for (let i = 0; i < bytes.length; i++) out.push(bytes[i]);
                }
                if (typeof totalLength === "number") return new Buffer(out.slice(0, totalLength));
                return new Buffer(out);
            }
            static byteLength(str, encoding) {
                return Buffer.from(String(str), encoding).length;
            }
            toString(encoding, start, end) {
                const slice = this._bytes.slice(start || 0, end === undefined ? this.length : end);
                const enc = (encoding || "utf8").toLowerCase();
                if (enc === "hex") return __hexEncode(slice);
                if (enc === "base64") return __b64Encode(slice);
                if (enc === "latin1" || enc === "binary") return slice.map((b) => String.fromCharCode(b)).join("");
                return __utf8Decode(slice);
            }
            slice(start, end) { return new Buffer(this._bytes.slice(start, end)); }
            subarray(start, end) { return this.slice(start, end); }
            equals(other) {
                if (!(other instanceof Buffer) || other.length !== this.length) return false;
                for (let i = 0; i < this.length; i++) if (this._bytes[i] !== other._bytes[i]) return false;
                return true;
            }
            copy(target, targetStart, sourceStart, sourceEnd) {
                const ts = targetStart || 0;
                const ss = sourceStart || 0;
                const se = sourceEnd === undefined ? this.length : sourceEnd;
                let copied = 0;
                for (let i = ss; i < se && ts + copied < target.length; i++) {
                    target._bytes[ts + copied] = this._bytes[i];
                    target[ts + copied] = this._bytes[i];
                    copied++;
                }
                return copied;
            }
            readUInt8(offset) { return this._bytes[offset || 0]; }
            writeUInt8(val, offset) { const o = offset || 0; this._bytes[o] = val & 0xff; this[o] = this._bytes[o]; return o + 1; }
            readUInt32BE(offset) {
                const o = offset || 0;
                return ((this._bytes[o] << 24) | (this._bytes[o + 1] << 16) | (this._bytes[o + 2] << 8) | this._bytes[o + 3]) >>> 0;
            }
        }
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
                this._writeFn = opts && opts.write;
                this.writableEnded = false;
            }
            write(chunk, cb) {
                const len = chunk && chunk.length ? chunk.length : 1;
                this._buffered += len;
                const finish = () => {
                    this._buffered = Math.max(0, this._buffered - len);
                    if (this._buffered < this.highWaterMark) this.emit("drain");
                    if (typeof cb === "function") cb();
                };
                if (typeof this._writeFn === "function") this._writeFn(chunk, "utf8", finish);
                else finish();
                return this._buffered < this.highWaterMark;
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
        globalThis.__nodeModules.stream = { Stream, Readable, Writable, Duplex: Transform, Transform, PassThrough, pipeline };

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
