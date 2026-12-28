use std::time::{SystemTime, UNIX_EPOCH};

use atom_vm::{HostError, Value, VmContext, VmError};

/// Instala ND-01 (`console`, `util`), ND-02 (`process`) e ND-03 (`events`, `AbortController`).
pub fn install_nd01_03(ctx: &mut VmContext) -> Result<(), VmError> {
    // Funções nativas de apoio para console / process / hrtime
    ctx.register_global_fn("__atom_stdout", 1, |host, _this, args| {
        let s = host.to_string(args.first().copied().unwrap_or(Value::UNDEFINED))?;
        let units = host.string_units(s).unwrap_or_default();
        println!("{}", String::from_utf16_lossy(&units));
        Ok(Value::UNDEFINED)
    })?;
    ctx.register_global_fn("__atom_stderr", 1, |host, _this, args| {
        let s = host.to_string(args.first().copied().unwrap_or(Value::UNDEFINED))?;
        let units = host.string_units(s).unwrap_or_default();
        eprintln!("{}", String::from_utf16_lossy(&units));
        Ok(Value::UNDEFINED)
    })?;
    ctx.register_global_fn("__atom_cwd", 0, |host, _this, _args| {
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| ".".to_string());
        host.intern_utf8(&cwd)
    })?;
    ctx.register_global_fn("__atom_hrtime_ns", 0, |_host, _this, _args| {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as f64)
            .unwrap_or(0.0);
        Ok(Value::from_f64(ns))
    })?;
    ctx.register_global_fn("__atom_exit", 1, |host, _this, args| {
        let code = args
            .first()
            .copied()
            .and_then(|v| host.to_number(v).ok())
            .unwrap_or(0.0) as i32;
        Err(HostError::Error(format!("process.exit({code})")))
    })?;

    // ND-01: console & util
    ctx.eval_script(
        r#"
        function __atomInspect(val, depth) {
            if (val === null) return "null";
            if (val === undefined) return "undefined";
            if (typeof val === "string") return "'" + val + "'";
            if (typeof val === "number" || typeof val === "boolean" || typeof val === "bigint") return String(val);
            if (typeof val === "symbol") return val.toString();
            if (typeof val === "function") return "[Function: " + (val.name || "anonymous") + "]";
            if (Array.isArray(val)) {
                return "[ " + val.map((x) => __atomInspect(x, (depth || 2) - 1)).join(", ") + " ]";
            }
            if (val instanceof Error) return val.stack || (val.name + ": " + val.message);
            const keys = Object.keys(val);
            if (keys.length === 0) return "{}";
            return "{ " + keys.map((k) => k + ": " + __atomInspect(val[k], (depth || 2) - 1)).join(", ") + " }";
        }

        function __atomFormat(fmt, ...args) {
            if (typeof fmt !== "string") {
                return [fmt, ...args].map((a) => (typeof a === "string" ? a : __atomInspect(a))).join(" ");
            }
            let i = 0;
            let out = "";
            for (let p = 0; p < fmt.length; p++) {
                if (fmt[p] === "%" && p + 1 < fmt.length && i < args.length) {
                    const spec = fmt[p + 1];
                    if (spec === "s") { out += String(args[i++]); p++; continue; }
                    if (spec === "d" || spec === "i") { out += String(parseInt(args[i++], 10)); p++; continue; }
                    if (spec === "f") { out += String(parseFloat(args[i++])); p++; continue; }
                    if (spec === "j") { out += JSON.stringify(args[i++]); p++; continue; }
                    if (spec === "o" || spec === "O") { out += __atomInspect(args[i++]); p++; continue; }
                    if (spec === "%") { out += "%"; p++; continue; }
                }
                out += fmt[p];
            }
            while (i < args.length) {
                out += " " + (typeof args[i] === "string" ? args[i] : __atomInspect(args[i]));
                i++;
            }
            return out;
        }

        globalThis.console = {
            log: (...args) => __atom_stdout(__atomFormat(...args)),
            info: (...args) => __atom_stdout(__atomFormat(...args)),
            warn: (...args) => __atom_stderr(__atomFormat(...args)),
            error: (...args) => __atom_stderr(__atomFormat(...args)),
            debug: (...args) => __atom_stdout(__atomFormat(...args)),
            assert: (cond, ...args) => { if (!cond) __atom_stderr("Assertion failed: " + __atomFormat(...args)); },
            dir: (obj) => __atom_stdout(__atomInspect(obj)),
        };

        const utilMod = {
            format: __atomFormat,
            inspect: (val, opts) => __atomInspect(val, opts && opts.depth),
            inherits: (ctor, superCtor) => {
                ctor.super_ = superCtor;
                Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
            },
            promisify: (fn) => (...args) => new Promise((resolve, reject) => {
                fn(...args, (err, res) => (err ? reject(err) : resolve(res)));
            }),
            callbackify: (fn) => (...args) => {
                const cb = args.pop();
                Promise.resolve(fn(...args)).then((v) => cb(null, v), (e) => cb(e));
            },
            deprecate: (fn, msg) => {
                let warned = false;
                return function(...args) {
                    if (!warned) {
                        warned = true;
                        if (msg) console.warn("DeprecationWarning: " + msg);
                    }
                    return fn.apply(this, args);
                };
            },
            debuglog: () => () => {},
            types: {
                isArrayBuffer: (v) => v instanceof ArrayBuffer,
                isDate: (v) => v instanceof Date,
                isRegExp: (v) => v instanceof RegExp,
                isPromise: (v) => v instanceof Promise,
            },
        };
        globalThis.__nodeModules.util = utilMod;
        globalThis.__nodeModules.console = globalThis.console;

        if (typeof Error.stackTraceLimit !== "number") Error.stackTraceLimit = 10;
        if (typeof Error.captureStackTrace !== "function") {
            Error.captureStackTrace = function captureStackTrace(target) {
                const makeSite = (file, line, col, fnName) => ({
                    getFileName: () => file,
                    getLineNumber: () => line,
                    getColumnNumber: () => col,
                    isEval: () => false,
                    getEvalOrigin: () => undefined,
                    getFunctionName: () => fnName,
                    getTypeName: () => null,
                    getMethodName: () => null,
                    isToplevel: () => true,
                    isNative: () => false,
                    isConstructor: () => false,
                    toString: () => (fnName || "<anonymous>") + " (" + file + ":" + line + ":" + col + ")"
                });
                const sites = [
                    makeSite("index.js", 1, 1, "captureStackTrace"),
                    makeSite("index.js", 1, 1, "caller"),
                    makeSite("index.js", 1, 1, "module")
                ];
                if (typeof Error.prepareStackTrace === "function") {
                    target.stack = Error.prepareStackTrace(target, sites);
                } else {
                    target.stack = "Error\n" + sites.map((s) => "    at " + s.toString()).join("\n");
                }
            };
        }

        if (typeof Symbol === "function" && Symbol.iterator) {
            const iterProto = {};
            iterProto[Symbol.iterator] = function() { return this; };
            const makeIterFn = (proto, getNext) => function() {
                let idx = 0;
                const self = this;
                const it = Object.create(proto);
                it.next = () => getNext(self, idx++);
                return it;
            };
            if (typeof Array.prototype[Symbol.iterator] !== "function") {
                const arrIterProto = Object.create(iterProto);
                Array.prototype.values = makeIterFn(arrIterProto, (a, i) => i < a.length ? { value: a[i], done: false } : { value: undefined, done: true });
                Array.prototype[Symbol.iterator] = Array.prototype.values;
            }
            if (typeof String.prototype[Symbol.iterator] !== "function") {
                const strIterProto = Object.create(iterProto);
                String.prototype[Symbol.iterator] = makeIterFn(strIterProto, (s, i) => i < s.length ? { value: s[i], done: false } : { value: undefined, done: true });
            }
            if (typeof Map === "function" && typeof Map.prototype[Symbol.iterator] !== "function") {
                const mapIterProto = Object.create(iterProto);
                Map.prototype.entries = function() {
                    const items = [];
                    this.forEach((v, k) => items.push([k, v]));
                    return makeIterFn(mapIterProto, (a, i) => i < a.length ? { value: a[i], done: false } : { value: undefined, done: true }).call(items);
                };
                Map.prototype[Symbol.iterator] = Map.prototype.entries;
            }
            if (typeof Set === "function" && typeof Set.prototype[Symbol.iterator] !== "function") {
                const setIterProto = Object.create(iterProto);
                Set.prototype.values = function() {
                    const items = [];
                    this.forEach((v) => items.push(v));
                    return makeIterFn(setIterProto, (a, i) => i < a.length ? { value: a[i], done: false } : { value: undefined, done: true }).call(items);
                };
                Set.prototype[Symbol.iterator] = Set.prototype.values;
            }
        }

        const origStrReplace = String.prototype.replace;
        String.prototype.replace = function replace(search, repl) {
            const str = String(this);
            if (!(search instanceof RegExp)) {
                return origStrReplace.call(str, search, repl);
            }
            const isGlobal = Boolean(search.global);
            if (isGlobal) search.lastIndex = 0;
            let out = "";
            let lastEnd = 0;
            const isFn = typeof repl === "function";
            while (true) {
                const m = search.exec(str);
                if (!m) break;
                const idx = m.index;
                out += str.slice(lastEnd, idx);
                if (isFn) {
                    const args = [];
                    for (let i = 0; i < m.length; i++) args.push(m[i]);
                    args.push(idx, str);
                    out += String(repl.apply(undefined, args));
                } else {
                    const tpl = String(repl);
                    let res = "";
                    for (let i = 0; i < tpl.length; i++) {
                        if (tpl[i] === "$" && i + 1 < tpl.length) {
                            const nxt = tpl[i + 1];
                            if (nxt === "$") { res += "$"; i++; continue; }
                            if (nxt === "&") { res += m[0]; i++; continue; }
                            if (nxt >= "1" && nxt <= "9") {
                                const gi = Number(nxt);
                                if (gi < m.length) { res += m[gi] ?? ""; i++; continue; }
                            }
                        }
                        res += tpl[i];
                    }
                    out += res;
                }
                lastEnd = idx + m[0].length;
                if (!isGlobal) break;
                if (m[0].length === 0) {
                    if (lastEnd >= str.length) break;
                    search.lastIndex = lastEnd + 1;
                }
            }
            out += str.slice(lastEnd);
            return out;
        };

        if (typeof String.prototype.match !== "function") {
            String.prototype.match = function match(re) {
                const str = String(this);
                const rx = re instanceof RegExp ? re : new RegExp(re === undefined ? "" : String(re));
                if (!rx.global) return rx.exec(str);
                rx.lastIndex = 0;
                const res = [];
                while (true) {
                    const m = rx.exec(str);
                    if (!m) break;
                    res.push(m[0]);
                    if (m[0].length === 0) {
                        if (rx.lastIndex >= str.length) break;
                        rx.lastIndex += 1;
                    }
                }
                return res.length > 0 ? res : null;
            };
        }

        if (typeof String.prototype.search !== "function") {
            String.prototype.search = function search(re) {
                const str = String(this);
                const rx = re instanceof RegExp ? re : new RegExp(re === undefined ? "" : String(re));
                const prev = rx.lastIndex;
                rx.lastIndex = 0;
                const m = rx.exec(str);
                rx.lastIndex = prev;
                return m ? m.index : -1;
            };
        }

        const origStrSplit = String.prototype.split;
        String.prototype.split = function split(sep, limit) {
            const str = String(this);
            if (!(sep instanceof RegExp)) {
                return origStrSplit.call(str, sep, limit);
            }
            const lim = limit === undefined ? 0xffffffff : (Number(limit) >>> 0);
            if (lim === 0) return [];
            const flags = (sep.flags || "").includes("g") ? sep.flags : (sep.flags || "") + "g";
            const rx = new RegExp(sep.source, flags);
            const out = [];
            let lastEnd = 0;
            while (out.length < lim) {
                const m = rx.exec(str);
                if (!m) break;
                if (m[0].length === 0 && m.index === lastEnd) {
                    if (lastEnd >= str.length) break;
                    rx.lastIndex = lastEnd + 1;
                    continue;
                }
                out.push(str.slice(lastEnd, m.index));
                for (let i = 1; i < m.length && out.length < lim; i++) {
                    out.push(m[i]);
                }
                lastEnd = m.index + m[0].length;
                if (m[0].length === 0) rx.lastIndex = lastEnd + 1;
            }
            if (out.length < lim) out.push(str.slice(lastEnd));
            return out;
        };

        Function.prototype.bind = function bind(thisArg) {
            if (typeof this !== "function") {
                throw new TypeError("Function.prototype.bind called on non-callable");
            }
            const target = this;
            const boundArgs = [];
            for (let i = 1; i < arguments.length; i++) boundArgs.push(arguments[i]);
            return function() {
                const allArgs = [];
                for (let i = 0; i < boundArgs.length; i++) allArgs.push(boundArgs[i]);
                for (let i = 0; i < arguments.length; i++) allArgs.push(arguments[i]);
                if (new.target) {
                    const obj = Object.create(target.prototype || Object.prototype);
                    const res = target.apply(obj, allArgs);
                    return (res !== null && (typeof res === "object" || typeof res === "function")) ? res : obj;
                }
                return target.apply(thisArg, allArgs);
            };
        };

        globalThis.__nodeModules.diagnostics_channel = {
            hasSubscribers: () => false,
            channel: (name) => ({
                name,
                hasSubscribers: false,
                subscribe: () => {},
                unsubscribe: () => false,
                publish: () => {},
            }),
            subscribe: () => {},
            unsubscribe: () => false,
            tracingChannel: () => {
                const mk = () => ({ hasSubscribers: false, subscribe: () => {}, unsubscribe: () => false, publish: () => {} });
                return {
                    start: mk(),
                    end: mk(),
                    asyncStart: mk(),
                    asyncEnd: mk(),
                    error: mk(),
                    hasSubscribers: false,
                    subscribe: () => {},
                    unsubscribe: () => false,
                    traceSync: (fn, ctx, thisArg, ...args) => fn.apply(thisArg, args),
                    tracePromise: (fn, ctx, thisArg, ...args) => fn.apply(thisArg, args),
                    traceCallback: (fn, pos, ctx, thisArg, ...args) => fn.apply(thisArg, args),
                };
            },
        };
        "#,
    )?;

    // ND-02: process
    let platform = if cfg!(target_os = "windows") {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86"
    };
    let pid = std::process::id();
    let argv_json = format!(
        "[{}]",
        std::env::args()
            .map(|a| format!("{:?}", a))
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut env_pairs = Vec::new();
    for (k, v) in std::env::vars() {
        env_pairs.push(format!("{:?}:{:?}", k, v));
    }
    let env_json = format!("{{{}}}", env_pairs.join(","));

    ctx.eval_script(&format!(
        r#"
        const proc = globalThis.process || {{}};
        proc.argv = {argv_json};
        proc.env = {env_json};
        proc.platform = "{platform}";
        proc.arch = "{arch}";
        proc.version = "v26.15.0";
        proc.versions = {{ node: "26.15.0", atom: "0.1.15" }};
        proc.pid = {pid};
        proc.exitCode = 0;
        proc.cwd = () => __atom_cwd();
        proc.exit = (code) => __atom_exit(code ?? proc.exitCode ?? 0);
        proc.hrtime = (prev) => {{
            const ns = __atom_hrtime_ns();
            const sec = Math.floor(ns / 1e9);
            const rem = Math.floor(ns % 1e9);
            if (Array.isArray(prev)) {{
                let ds = sec - prev[0];
                let dn = rem - prev[1];
                if (dn < 0) {{ ds -= 1; dn += 1e9; }}
                return [ds, dn];
            }}
            return [sec, rem];
        }};
        proc.hrtime.bigint = () => BigInt(Math.floor(__atom_hrtime_ns()));
        proc.memoryUsage = () => ({{ rss: 0, heapTotal: 0, heapUsed: 0, external: 0 }});
        proc.on = proc.on || (() => proc);
        proc.once = proc.once || (() => proc);
        proc.off = proc.off || (() => proc);
        proc.emit = proc.emit || (() => false);
        proc.stdout = {{ write: (s) => {{ const t = String(s); __atom_stdout(t.endsWith("\n") ? t.slice(0, -1) : t); return true; }}, isTTY: false }};
        proc.stderr = {{ write: (s) => {{ const t = String(s); __atom_stderr(t.endsWith("\n") ? t.slice(0, -1) : t); return true; }}, isTTY: false }};
        globalThis.process = proc;
        globalThis.__nodeModules.process = proc;
        const timers = {{
            setTimeout: globalThis.setTimeout,
            clearTimeout: globalThis.clearTimeout,
            setInterval: globalThis.setInterval,
            clearInterval: globalThis.clearInterval,
            setImmediate: globalThis.setImmediate,
            clearImmediate: globalThis.clearImmediate,
        }};
        timers.promises = {{
            setTimeout: (delay, value) => new Promise((resolve) => timers.setTimeout(() => resolve(value), delay)),
            setImmediate: (value) => new Promise((resolve) => timers.setImmediate(() => resolve(value))),
        }};
        globalThis.__nodeModules.timers = timers;
        globalThis.__nodeModules["timers/promises"] = timers.promises;
        "#,
    ))?;

    // ND-03: events & AbortController
    ctx.eval_script(
        r#"
        class EventEmitter {
            constructor() {
                this._events = null;
                this._maxListeners = 10;
            }
            on(event, listener) {
                if (typeof listener !== "function") throw new TypeError("listener must be a function");
                if (!this._events) this._events = Object.create(null);
                if (!this._events[event]) this._events[event] = [];
                this._events[event].push(listener);
                return this;
            }
            addListener(event, listener) { return this.on(event, listener); }
            once(event, listener) {
                const wrapper = (...args) => {
                    this.off(event, wrapper);
                    return listener.apply(this, args);
                };
                wrapper._orig = listener;
                return this.on(event, wrapper);
            }
            off(event, listener) {
                if (!this._events) return this;
                const list = this._events[event];
                if (!list) return this;
                this._events[event] = list.filter((fn) => fn !== listener && fn._orig !== listener);
                return this;
            }
            removeListener(event, listener) { return this.off(event, listener); }
            removeAllListeners(event) {
                if (event === undefined || !this._events) this._events = Object.create(null);
                else delete this._events[event];
                return this;
            }
            emit(event) {
                if (!this._events) return false;
                const list = this._events[event];
                if (!list || list.length === 0) return false;
                if (arguments.length === 1) {
                    const copy0 = list.slice();
                    for (let i = 0; i < copy0.length; i++) copy0[i].call(this);
                    return true;
                }
                const args = [];
                for (let i = 1; i < arguments.length; i++) args.push(arguments[i]);
                const copy = list.slice();
                for (let i = 0; i < copy.length; i++) copy[i].apply(this, args);
                return true;
            }
            listenerCount(event) {
                return (this._events && this._events[event]) ? this._events[event].length : 0;
            }
            listeners(event) {
                return (this._events && this._events[event]) ? [...this._events[event]] : [];
            }
            eventNames() { return this._events ? Object.keys(this._events) : []; }
            setMaxListeners(n) { this._maxListeners = n; return this; }
            getMaxListeners() { return this._maxListeners; }
        }
        EventEmitter.EventEmitter = EventEmitter;
        globalThis.__nodeModules.events = EventEmitter;

        class AbortSignal extends EventEmitter {
            constructor() {
                super();
                this.aborted = false;
                this.reason = undefined;
                this.onabort = null;
            }
            throwIfAborted() {
                if (this.aborted) throw this.reason ?? new Error("Aborted");
            }
            addEventListener(type, fn) { this.on(type, fn); }
            removeEventListener(type, fn) { this.off(type, fn); }
            static abort(reason) {
                const sig = new AbortSignal();
                sig.aborted = true;
                sig.reason = reason ?? new Error("AbortError");
                return sig;
            }
        }
        class AbortController {
            constructor() { this.signal = new AbortSignal(); }
            abort(reason) {
                if (this.signal.aborted) return;
                this.signal.aborted = true;
                this.signal.reason = reason ?? new Error("AbortError");
                if (typeof this.signal.onabort === "function") this.signal.onabort({ type: "abort" });
                this.signal.emit("abort", { type: "abort" });
            }
        }
        globalThis.AbortSignal = AbortSignal;
        globalThis.AbortController = AbortController;
        "#,
    )?;

    Ok(())
}
