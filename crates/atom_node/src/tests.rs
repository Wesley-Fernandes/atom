use atom_vm::VmContext;

use crate::install_node_compat;

#[test]
fn nd01_03_console_util_process_events_abort() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();

    let formatted = ctx
        .eval_expression("require('node:util').format('%s:%d', 'port', 8080)")
        .unwrap();
    assert_eq!(ctx.format_value(formatted).unwrap(), "port:8080");

    let inspected = ctx
        .eval_expression("require('util').inspect({ a: 1, b: 'hi' })")
        .unwrap();
    assert_eq!(ctx.format_value(inspected).unwrap(), "{ a: 1, b: 'hi' }");

    let plat = ctx.eval_expression("process.platform").unwrap();
    let plat_s = ctx.format_value(plat).unwrap();
    assert!(matches!(plat_s.as_str(), "win32" | "linux" | "darwin"));

    let ev_res = ctx
        .eval_script(
            r#"
            const EventEmitter = require("node:events");
            const ee = new EventEmitter();
            let count = 0;
            ee.once("ping", (x) => { count += x; });
            ee.emit("ping", 5);
            ee.emit("ping", 5);
            const ac = new AbortController();
            let aborted = false;
            ac.signal.addEventListener("abort", () => { aborted = true; });
            ac.abort("stop");
            globalThis.__nd03 = count === 5 && aborted && ac.signal.aborted && ac.signal.reason === "stop";
            "#,
        )
        .and_then(|_| ctx.get_global("__nd03"))
        .unwrap();
    assert_eq!(ev_res.as_bool(), Some(true));
}

#[test]
fn nd04_05_06_09_buffer_streams_path_url_web() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();

    let res = ctx
        .eval_script(
            r#"
            const assert = require("node:assert");
            const path = require("node:path");
            const { URL } = require("node:url");
            const { PassThrough, pipeline } = require("node:stream");

            const b = Buffer.from("ATOM", "utf8");
            assert.strictEqual(b.toString("hex"), "41544f4d");
            assert.strictEqual(Buffer.from("41544f4d", "hex").toString("utf8"), "ATOM");
            assert.strictEqual(Buffer.from(b.toString("base64"), "base64").toString("utf8"), "ATOM");

            assert.strictEqual(path.win32.join("C:\\app", "src\\index.ts"), "C:\\app\\src\\index.ts");
            assert.strictEqual(path.posix.join("/app", "src/index.ts"), "/app/src/index.ts");

            const u = new URL("https://example.com:8443/api?x=1&y=2#top");
            assert.strictEqual(u.hostname, "example.com");
            assert.strictEqual(u.port, "8443");
            assert.strictEqual(u.searchParams.get("y"), "2");

            const src = new PassThrough();
            const dst = new PassThrough();
            let got = "";
            dst.on("data", (c) => { got += c; });
            pipeline(src, dst, () => {});
            src.end("stream-ok");
            assert.strictEqual(got, "stream-ok");

            const clone = structuredClone({ a: [1, 2], nested: { ok: true } });
            assert.deepStrictEqual(clone, { a: [1, 2], nested: { ok: true } });
            globalThis.__nd_b2 = true;
            "#,
        )
        .and_then(|_| ctx.get_global("__nd_b2"))
        .unwrap();
    assert_eq!(res.as_bool(), Some(true));
}

#[test]
fn nd07_08_14_fs_als_os_child_process() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();

    let tmp = std::env::temp_dir().join("atom_nd07_test");
    let _ = std::fs::remove_dir_all(&tmp);
    let tmp_str = tmp.to_string_lossy().replace('\\', "\\\\");

    let res = ctx
        .eval_script(&format!(
            r#"
            const assert = require("node:assert");
            const fs = require("node:fs");
            const path = require("node:path");
            const os = require("node:os");
            const {{ AsyncLocalStorage }} = require("node:async_hooks");
            const cp = require("node:child_process");

            const dir = "{tmp_str}";
            fs.mkdirSync(dir, {{ recursive: true }});
            const file = path.join(dir, "hello.txt");
            fs.writeFileSync(file, "atom-fs");
            assert.strictEqual(fs.readFileSync(file, "utf8"), "atom-fs");
            assert.strictEqual(fs.readdirSync(dir)[0], "hello.txt");

            let enoent = false;
            try {{ fs.readFileSync(path.join(dir, "missing.txt")); }} catch (e) {{ enoent = e.code === "ENOENT"; }}
            assert.ok(enoent);

            const als = new AsyncLocalStorage();
            const got = als.run({{ reqId: 7 }}, () => als.getStore().reqId);
            assert.strictEqual(got, 7);
            assert.strictEqual(als.getStore(), undefined);

            assert.ok(os.tmpdir().length > 0);
            const out = cp.execSync("echo ok-atom").toString("utf8").trim();
            assert.strictEqual(out, "ok-atom");

            fs.rmSync(dir, {{ recursive: true }});
            globalThis.__nd_b3 = true;
            "#,
        ))
        .and_then(|_| ctx.get_global("__nd_b3"))
        .unwrap();
    assert_eq!(res.as_bool(), Some(true));
}

#[test]
fn nd10_13_net_dns_http_smuggling_and_dgram() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();

    // ND-12: Rejeição de request smuggling (TE + CL ou CL duplicado)
    assert!(
        crate::nd10_13_net_http::parse_http_request_strict(
            "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 0\r\nTransfer-Encoding: chunked\r\n\r\n"
        )
        .is_err()
    );
    assert!(
        crate::nd10_13_net_http::parse_http_request_strict(
            "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab"
        )
        .is_err()
    );

    let res = ctx
        .eval_script(
            r#"
            const assert = require("node:assert");
            const net = require("node:net");
            const dns = require("node:dns");
            const dgram = require("node:dgram");

            assert.strictEqual(net.isIP("127.0.0.1"), 4);
            assert.strictEqual(net.isIP("::1"), 6);

            let resolved = null;
            dns.lookup("127.0.0.1", (err, addr, fam) => { resolved = addr; });
            assert.strictEqual(resolved, "127.0.0.1");

            // TCP loopback
            const srv = net.createServer((sock) => {
                const req = sock.readOnce();
                sock.end("pong:" + req);
            });
            srv.listen(0, "127.0.0.1");
            const client = net.connect(srv.address().port, "127.0.0.1");
            client.write("ping");
            srv.acceptOne();
            const reply = client.readOnce();
            assert.strictEqual(reply, "pong:ping");
            client.end();
            srv.close();

            // UDP loopback
            const u1 = dgram.createSocket("udp4");
            const u2 = dgram.createSocket("udp4");
            u1.bind(0, "127.0.0.1");
            u2.bind(0, "127.0.0.1");
            u2.send("udp-ok", u1.address().port, "127.0.0.1");
            assert.strictEqual(u1.recvOnce(), "udp-ok");

            globalThis.__nd_b4 = true;
            "#,
        )
        .and_then(|_| ctx.get_global("__nd_b4"))
        .unwrap();
    assert_eq!(res.as_bool(), Some(true));
}

#[test]
fn nd15_19_workers_crypto_zlib_vm_sqlite_wasm_express() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();

    let res = ctx
        .eval_script(
            r#"
            const assert = require("node:assert");
            const crypto = require("node:crypto");
            const zlib = require("node:zlib");
            const { Worker } = require("node:worker_threads");
            const vm = require("node:vm");
            const { DatabaseSync } = require("node:sqlite");
            const testMod = require("node:test");
            const http = require("node:http");

            // ND-16: Vetor SHA-256 conhecido ("abc")
            const h = crypto.createHash("sha256").update("abc").digest("hex");
            assert.strictEqual(h, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
            const h1 = crypto.createHash("sha1").update("abc").digest("hex");
            assert.strictEqual(h1, "a9993e364706816aba3e25717850c26c9cd0d89d");

            // ND-16: gzip/gunzip roundtrip
            const gz = zlib.gzipSync("hello-atom-zlib");
            assert.strictEqual(zlib.gunzipSync(gz).toString("utf8"), "hello-atom-zlib");

            // ND-15: worker_threads com heap isolado por thread
            const w = new Worker("const { parentPort, workerData } = require('node:worker_threads'); parentPort.postMessage(workerData.n * 2);", {
                eval: true,
                workerData: { n: 21 },
            });
            let workerOut = 0;
            w.on("message", (v) => { workerOut = v; });
            w.drainMessages();
            assert.strictEqual(workerOut, 42);

            // ND-17: vm, node:test, node:sqlite
            assert.strictEqual(vm.runInNewContext("20 + 22"), 42);
            const db = new DatabaseSync(":memory:");
            db.exec("CREATE TABLE items (name TEXT)");
            db.prepare("INSERT INTO items (name) VALUES (?)").run("atom");
            assert.strictEqual(db.prepare("SELECT * FROM items").all().length, 1);

            testMod("smoke", () => { assert.ok(true); });

            // ND-18: WebAssembly magic validation
            assert.strictEqual(WebAssembly.validate([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]), true);
            assert.strictEqual(WebAssembly.validate([1, 2, 3]), false);

            // ND-19: Express-style app sobre node:http
            function createExpressApp() {
                const routes = {};
                return {
                    get: (p, fn) => { routes["GET " + p] = fn; },
                    handle: (req, res) => {
                        const fn = routes[req.method + " " + req.url];
                        res.json = (obj) => {
                            res.setHeader("content-type", "application/json");
                            res.end(JSON.stringify(obj));
                        };
                        if (fn) fn(req, res);
                        else res.writeHead(404).end("Not Found");
                    },
                };
            }
            const app = createExpressApp();
            app.get("/ping", (req, res) => res.json({ ok: true }));
            const srv = http.createServer(app.handle);
            srv.listen(0, "127.0.0.1");
            const net = require("node:net");
            const cli = net.connect(srv.address().port, "127.0.0.1");
            cli.write("GET /ping HTTP/1.1\r\nHost: localhost\r\n\r\n");
            srv.acceptOne();
            const rawResp = cli.readOnce();
            assert.ok(rawResp.includes("{\"ok\":true}"));
            assert.ok(rawResp.toLowerCase().includes("date: "));
            assert.ok(rawResp.includes("keep-alive: timeout=5"));
            cli.end();
            srv.close();

            const plainSrv = http.createServer((req, res) => res.end("ok"));
            plainSrv.listen(0, "127.0.0.1");
            const cli2 = net.connect(plainSrv.address().port, "127.0.0.1");
            cli2.write("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
            plainSrv.acceptOne();
            const plainResp = cli2.readOnce();
            assert.ok(!plainResp.toLowerCase().includes("content-type:"));
            cli2.end();
            plainSrv.close();

            globalThis.__nd_b5 = true;
            "#,
        )
        .and_then(|_| ctx.get_global("__nd_b5"))
        .unwrap();
    assert_eq!(res.as_bool(), Some(true));
}

#[test]
fn nd10_13_http_date_formats_rfc_7231() {
    assert_eq!(
        crate::nd10_13_net_http::http_date_from_secs(0),
        "Thu, 01 Jan 1970 00:00:00 GMT"
    );
    assert_eq!(
        crate::nd10_13_net_http::http_date_from_secs(784111777),
        "Sun, 06 Nov 1994 08:49:37 GMT"
    );
}

#[test]
fn esm_imports_node_builtin_specifiers() {
    let tmp = std::env::temp_dir().join("atom_nd_esm_node_builtin");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(
        tmp.join("main.mjs"),
        r#"
        import path from "node:path";
        import { basename } from "node:path";
        import { EventEmitter } from "node:events";
        globalThis.__esmNodeBuiltin =
            typeof path.basename === "function" &&
            basename("q.js") === "q.js" &&
            typeof EventEmitter === "function";
        "#,
    )
    .unwrap();

    let mut rt = atom_runtime::AtomRuntime::new(None).unwrap();
    install_node_compat(&mut rt.ctx).unwrap();
    rt.run_entry("./main.mjs", &tmp).unwrap();
    let value = rt.ctx.get_global("__esmNodeBuiltin").unwrap();
    assert_eq!(value.as_bool(), Some(true));
    let _ = std::fs::remove_dir_all(&tmp);
}
