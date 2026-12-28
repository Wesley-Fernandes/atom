use atom_vm::{VmContext, VmError};

/// Instala ND-06 (`path`, `url`, `querystring`, `string_decoder`, `assert`) e ND-09 (`TextEncoder`, `TextDecoder`, `Blob`, `structuredClone`).
pub fn install_nd06_09(ctx: &mut VmContext) -> Result<(), VmError> {
    ctx.register_global_fn("__atom_path_extname", 2, |host, _this, args| {
        let v = args.first().copied().unwrap_or(atom_vm::Value::UNDEFINED);
        let is_win = args.get(1).map(|x| host.to_boolean(*x)).unwrap_or(false);
        let units = if let Some(u) = host.string_units(v) {
            u
        } else {
            let s = host.to_string(v)?;
            host.string_units(s).unwrap_or_default()
        };
        let mut start = 0usize;
        let mut dot: isize = -1;
        for (i, &u) in units.iter().enumerate() {
            if u == 47 || (is_win && u == 92) {
                start = i + 1;
                dot = -1;
            } else if u == 46 {
                dot = i as isize;
            }
        }
        if dot > start as isize {
            host.intern_utf16(&units[dot as usize..])
        } else {
            host.intern_utf16(&[])
        }
    })?;
    ctx.eval_script(
        r##"
        function __makePath(isWin) {
            const sep = isWin ? "\\" : "/";
            const alt = isWin ? "/" : "\\";
            function normSlashes(p) {
                const s = typeof p === "string" ? p : String(p);
                if (!isWin) return s;
                return s.indexOf("/") >= 0 ? s.replaceAll("/", "\\") : s;
            }
            function isAbsolute(p) {
                const s = String(p);
                if (isWin) return (s.length >= 2 && s[1] === ":") || s.startsWith("\\") || s.startsWith("/");
                return s.startsWith("/");
            }
            function normalize(p) {
                const s = normSlashes(p);
                const abs = isAbsolute(s);
                const parts = s.split(sep).filter((x) => x.length > 0 && x !== ".");
                const stack = [];
                for (const part of parts) {
                    if (part === "..") {
                        if (stack.length > 0 && stack[stack.length - 1] !== "..") stack.pop();
                        else if (!abs) stack.push("..");
                    } else {
                        stack.push(part);
                    }
                }
                let res = stack.join(sep);
                if (abs && (!isWin || !res.includes(":"))) res = sep + res;
                return res || (abs ? sep : ".");
            }
            function join(...parts) {
                return normalize(parts.filter((p) => p !== undefined && p !== "").join(sep));
            }
            function resolve(...parts) {
                let acc = "";
                for (let i = parts.length - 1; i >= 0; i--) {
                    const p = parts[i];
                    if (!p) continue;
                    acc = acc ? p + sep + acc : p;
                    if (isAbsolute(p)) break;
                }
                if (!isAbsolute(acc)) acc = process.cwd() + sep + acc;
                return normalize(acc);
            }
            function dirname(p) {
                const s = normSlashes(p);
                const idx = s.lastIndexOf(sep);
                if (idx <= 0) return idx === 0 ? sep : ".";
                return s.slice(0, idx);
            }
            function basename(p, ext) {
                const s = normSlashes(p);
                const idx = s.lastIndexOf(sep);
                let b = idx >= 0 ? s.slice(idx + 1) : s;
                if (ext && b.endsWith(ext)) b = b.slice(0, b.length - ext.length);
                return b;
            }
            function extname(p) {
                return __atom_path_extname(p, isWin);
            }
            return {
                sep,
                delimiter: isWin ? ";" : ":",
                isAbsolute,
                normalize,
                join,
                resolve,
                dirname,
                basename,
                extname,
            };
        }
        const pathWin32 = __makePath(true);
        const pathPosix = __makePath(false);
        const pathMod = process.platform === "win32" ? Object.assign({}, pathWin32) : Object.assign({}, pathPosix);
        pathMod.win32 = pathWin32;
        pathMod.posix = pathPosix;
        globalThis.__nodeModules.path = pathMod;

        class URLSearchParams {
            constructor(init) {
                this._entries = [];
                if (typeof init === "string") {
                    const q = init.startsWith("?") ? init.slice(1) : init;
                    if (q) {
                        for (const pair of q.split("&")) {
                            const eq = pair.indexOf("=");
                            const k = eq >= 0 ? decodeURIComponent(pair.slice(0, eq).replaceAll("+", " ")) : decodeURIComponent(pair);
                            const v = eq >= 0 ? decodeURIComponent(pair.slice(eq + 1).replaceAll("+", " ")) : "";
                            this._entries.push([k, v]);
                        }
                    }
                }
            }
            get(name) { const f = this._entries.find(([k]) => k === name); return f ? f[1] : null; }
            getAll(name) { return this._entries.filter(([k]) => k === name).map(([, v]) => v); }
            has(name) { return this._entries.some(([k]) => k === name); }
            append(name, value) { this._entries.push([String(name), String(value)]); }
            set(name, value) {
                this.delete(name);
                this._entries.push([String(name), String(value)]);
            }
            delete(name) { this._entries = this._entries.filter(([k]) => k !== name); }
            entries() { return this._entries.map(([k, v]) => [k, v])[Symbol.iterator](); }
            keys() { return this._entries.map(([k]) => k)[Symbol.iterator](); }
            values() { return this._entries.map(([, v]) => v)[Symbol.iterator](); }
            [Symbol.iterator]() { return this.entries()[Symbol.iterator](); }
            toString() {
                return this._entries.map(([k, v]) => encodeURIComponent(k) + "=" + encodeURIComponent(v)).join("&");
            }
        }
        class URL {
            constructor(input, base) {
                let raw = String(input);
                if (base !== undefined && !raw.includes("://")) {
                    const b = new URL(base);
                    raw = b.origin + (raw.startsWith("/") ? raw : "/" + raw);
                }
                const schemeIdx = raw.indexOf("://");
                if (schemeIdx < 0) throw new TypeError("Invalid URL: " + raw);
                this.protocol = raw.slice(0, schemeIdx + 1).toLowerCase();
                let rest = raw.slice(schemeIdx + 3);
                const hashIdx = rest.indexOf("#");
                this.hash = hashIdx >= 0 ? rest.slice(hashIdx) : "";
                if (hashIdx >= 0) rest = rest.slice(0, hashIdx);
                const qIdx = rest.indexOf("?");
                this.search = qIdx >= 0 ? rest.slice(qIdx) : "";
                if (qIdx >= 0) rest = rest.slice(0, qIdx);
                const slashIdx = rest.indexOf("/");
                this.host = slashIdx >= 0 ? rest.slice(0, slashIdx) : rest;
                this.pathname = slashIdx >= 0 ? rest.slice(slashIdx) : "/";
                const colonIdx = this.host.indexOf(":");
                this.hostname = colonIdx >= 0 ? this.host.slice(0, colonIdx) : this.host;
                this.port = colonIdx >= 0 ? this.host.slice(colonIdx + 1) : "";
                this.origin = this.protocol + "//" + this.host;
                this.href = this.origin + this.pathname + this.search + this.hash;
                this.searchParams = new URLSearchParams(this.search);
            }
            toString() { return this.href; }
        }
        globalThis.URL = URL;
        globalThis.URLSearchParams = URLSearchParams;
        globalThis.__nodeModules.url = {
            URL,
            URLSearchParams,
            pathToFileURL: (p) => new URL("file:///" + String(p).replaceAll("\\", "/")),
            fileURLToPath: (u) => new URL(u).pathname.replaceAll("/", pathMod.sep),
        };

        globalThis.__nodeModules.querystring = {
            parse: (str) => {
                const p = new URLSearchParams(str);
                const obj = {};
                for (const [k, v] of p._entries) {
                    if (Object.prototype.hasOwnProperty.call(obj, k)) {
                        obj[k] = Array.isArray(obj[k]) ? [...obj[k], v] : [obj[k], v];
                    } else {
                        obj[k] = v;
                    }
                }
                return obj;
            },
            stringify: (obj) => {
                const p = new URLSearchParams();
                for (const k of Object.keys(obj || {})) p.append(k, obj[k]);
                return p.toString();
            },
            escape: encodeURIComponent,
            unescape: decodeURIComponent,
        };

        class StringDecoder {
            constructor(enc) { this.encoding = (enc || "utf8").toLowerCase(); }
            write(buf) { return Buffer.isBuffer(buf) ? buf.toString(this.encoding) : String(buf); }
            end(buf) { return buf ? this.write(buf) : ""; }
        }
        globalThis.__nodeModules.string_decoder = { StringDecoder };

        function __deepEq(a, b) {
            if (Object.is(a, b)) return true;
            if (typeof a !== typeof b || a === null || b === null || typeof a !== "object") return false;
            if (Array.isArray(a) !== Array.isArray(b)) return false;
            const ka = Object.keys(a), kb = Object.keys(b);
            if (ka.length !== kb.length) return false;
            return ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && __deepEq(a[k], b[k]));
        }
        class AssertionError extends Error {
            constructor(msg) { super(msg); this.name = "AssertionError"; }
        }
        function assert(val, msg) { if (!val) throw new AssertionError(msg || "Assertion failed"); }
        assert.ok = assert;
        assert.strictEqual = (a, b, msg) => { if (!Object.is(a, b)) throw new AssertionError(msg || (a + " !== " + b)); };
        assert.notStrictEqual = (a, b, msg) => { if (Object.is(a, b)) throw new AssertionError(msg || "Expected values to be strictly unequal"); };
        assert.equal = (a, b, msg) => { if (a != b) throw new AssertionError(msg || (a + " != " + b)); };
        assert.deepStrictEqual = (a, b, msg) => { if (!__deepEq(a, b)) throw new AssertionError(msg || "Deep strict equal failed"); };
        assert.throws = (fn, msg) => {
            let threw = false;
            try { fn(); } catch (_) { threw = true; }
            if (!threw) throw new AssertionError(msg || "Missing expected exception");
        };
        assert.AssertionError = AssertionError;
        globalThis.__nodeModules.assert = assert;

        // ND-09: TextEncoder, TextDecoder, Blob, structuredClone
        class TextEncoder {
            constructor() { this.encoding = "utf-8"; }
            encode(str) { return Buffer.from(String(str || ""), "utf8"); }
        }
        class TextDecoder {
            constructor(enc) { this.encoding = (enc || "utf-8").toLowerCase(); }
            decode(buf) {
                if (!buf) return "";
                if (Buffer.isBuffer(buf)) return buf.toString("utf8");
                return String(buf);
            }
        }
        class Blob {
            constructor(parts, opts) {
                const chunks = (parts || []).map((p) => (Buffer.isBuffer(p) ? p : Buffer.from(String(p), "utf8")));
                this._buf = Buffer.concat(chunks);
                this.size = this._buf.length;
                this.type = (opts && opts.type) || "";
            }
            async text() { return this._buf.toString("utf8"); }
            async arrayBuffer() { return new ArrayBuffer(this.size); }
        }
        function structuredClone(val) {
            if (val === null || typeof val !== "object") return val;
            if (val instanceof Date) return new Date(val.getTime());
            if (Array.isArray(val)) return val.map((x) => structuredClone(x));
            const out = {};
            for (const k of Object.keys(val)) out[k] = structuredClone(val[k]);
            return out;
        }
        globalThis.TextEncoder = TextEncoder;
        globalThis.TextDecoder = TextDecoder;
        globalThis.Blob = Blob;
        globalThis.structuredClone = structuredClone;
        "##,
    )?;
    Ok(())
}
