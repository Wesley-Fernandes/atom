use atom_runtime::AtomRuntime;
use atom_vm::VmContext;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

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
fn nd01_regexp_input_uses_object_to_primitive_methods() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const marker = {};
        let matched = false;
        try {
            /x/.exec({ toString() { throw marker; } });
        } catch (error) {
            matched = error === marker;
        }
        globalThis.__nd01_regexp_primitive = matched;
        "#,
    )
    .unwrap();
    assert_eq!(
        ctx.get_global("__nd01_regexp_primitive").unwrap().as_bool(),
        Some(true)
    );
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
            const { PassThrough, Writable, pipeline } = require("node:stream");

            const b = Buffer.from("ATOM", "utf8");
            assert.strictEqual(b.toString("hex"), "41544f4d");
            assert.strictEqual(Buffer.from("41544f4d", "hex").toString("utf8"), "ATOM");
            assert.strictEqual(Buffer.from(b.toString("base64"), "base64").toString("utf8"), "ATOM");
            const BufferSpecies = Buffer[Symbol.species];
            const speciesSlice = new BufferSpecies(b.buffer, b.byteOffset + 1, 2);
            assert.strictEqual(speciesSlice.toString("utf8"), "TO");
            const uint16 = Buffer.alloc(2);
            uint16.writeUInt16BE(0x1234, 0);
            assert.strictEqual(uint16.readUInt16BE(0), 0x1234);

            assert.strictEqual(path.win32.join("C:\\app", "src\\index.ts"), "C:\\app\\src\\index.ts");
            assert.strictEqual(path.posix.join("/app", "src/index.ts"), "/app/src/index.ts");

            const u = new URL("https://example.com:8443/api?x=1&y=2#top");
            assert.strictEqual(u.hostname, "example.com");
            assert.strictEqual(u.port, "8443");
            assert.strictEqual(u.searchParams.get("y"), "2");
            assert.deepStrictEqual([...u.searchParams.entries()], [["x", "1"], ["y", "2"]]);
            assert.deepStrictEqual(Object.fromEntries(u.searchParams.entries()), { x: "1", y: "2" });

            const src = new PassThrough();
            const dst = new PassThrough();
            let got = "";
            dst.on("data", (c) => { got += c; });
            pipeline(src, dst, () => {});
            src.end("stream-ok");
            assert.strictEqual(got, "stream-ok");

            class ReceiverLike extends Writable {
                _write(chunk, encoding, callback) {
                    this.received = chunk;
                    callback();
                }
            }
            const receiver = new ReceiverLike();
            let drained = false;
            receiver.on("drain", () => { drained = true; });
            receiver.write("receiver-ok");
            assert.strictEqual(receiver.received, "receiver-ok");
            assert.strictEqual(drained, false);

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
    atom_runtime::timers::install_timers(&mut ctx).unwrap();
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
            const timers = require("node:timers");
            const timerPromises = require("node:timers/promises");

            assert.strictEqual(global, globalThis);
            assert.strictEqual(timers.setTimeout, setTimeout);
            assert.strictEqual(timers.clearTimeout, clearTimeout);
            assert.strictEqual(timerPromises, timers.promises);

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

            const unsupportedProtocols = [
                [() => require("node:https").createServer(), "TLS is not supported"],
                [() => require("node:tls").connect({ host: "localhost", port: 443 }), "TLS is not supported"],
                [() => require("node:tls").createSecureContext(), "TLS is not supported"],
                [() => new (require("node:tls").TLSSocket)(), "TLS is not supported"],
                [() => require("node:http2").createServer(), "HTTP/2 is not supported"],
                [() => require("node:http2").connect("https://localhost"), "HTTP/2 is not supported"],
            ];
            for (const [invoke, message] of unsupportedProtocols) {
                let error;
                try { invoke(); } catch (caught) { error = caught; }
                assert.ok(error && error.message.includes(message));
            }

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
        import fs from "atom:fs";
        globalThis.__esmNodeBuiltin =
            typeof path.basename === "function" &&
            basename("q.js") === "q.js" &&
            typeof EventEmitter === "function" &&
            typeof fs.readFileSync === "function" &&
            typeof require("atom:fs").readFileSync === "function";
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

#[test]
fn http_server_emits_upgrade_and_preserves_websocket_bytes() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const http = require("node:http");
        const server = http.createServer(() => { throw new Error("upgrade routed as HTTP"); });
        server.on("upgrade", (req, socket, head) => {
            globalThis.__wsUpgradeSeen =
                req.url === "/echo" &&
                req.headers.upgrade.toLowerCase() === "websocket" &&
                head.length === 0;
            socket.on("data", (frame) => {
                globalThis.__wsFrameHex = frame.toString("hex");
                socket.write(Buffer.from([0x81, 0x02, 0x4f, 0x4b]));
            });
            socket.write(
                "HTTP/1.1 101 Switching Protocols\r\n" +
                "Upgrade: websocket\r\n" +
                "Connection: Upgrade\r\n" +
                "Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"
            );
        });
        server.listen(0, "127.0.0.1");
        globalThis.__wsServer = server;
        globalThis.__wsPort = server.address().port;
        "#,
    )
    .unwrap();
    let port = ctx.get_global("__wsPort").unwrap().as_f64().unwrap() as u16;

    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .write_all(
                b"GET /echo HTTP/1.1\r\n\
                  Host: localhost\r\n\
                  Upgrade: websocket\r\n\
                  Connection: Upgrade\r\n\
                  Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                  Sec-WebSocket-Version: 13\r\n\r\n",
            )
            .unwrap();

        let mut response = Vec::new();
        let mut byte = [0u8; 1];
        while !response.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            response.push(byte[0]);
        }

        assert!(response.starts_with(b"HTTP/1.1 101"));
        stream
            .write_all(&[0x81, 0x82, 0x01, 0x02, 0x03, 0x04, 0x69, 0x6b])
            .unwrap();

        let mut frame = [0; 4];
        stream.read_exact(&mut frame).unwrap();
        frame
    });

    ctx.eval_script("globalThis.__wsSocket = globalThis.__wsServer.acceptOne();")
        .unwrap();
    ctx.eval_script("globalThis.__wsSocket._pumpBlockingOnce();")
        .unwrap();
    assert_eq!(
        ctx.get_global("__wsUpgradeSeen").unwrap().as_bool(),
        Some(true)
    );
    let frame_hex = ctx.get_global("__wsFrameHex").unwrap();
    assert_eq!(ctx.format_value(frame_hex).unwrap(), "818201020304696b");
    assert_eq!(client.join().unwrap(), [0x81, 0x02, 0x4f, 0x4b]);
}

#[test]
fn net_pump_fairness_services_quiet_socket_during_flood() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const net = require("node:net");
        globalThis.__fairGotQuiet = false;
        globalThis.__fairMessage = "";
        globalThis.__fairFloodChunks = 0;
        let connectionIndex = 0;
        const server = net.createServer((socket) => {
            const isFlood = connectionIndex++ === 0;
            if (isFlood) globalThis.__fairFloodSocket = socket;
            else globalThis.__fairQuietSocket = socket;
            socket.on("data", (chunk) => {
                if (isFlood) {
                    globalThis.__fairFloodChunks++;
                    let spin = 0;
                    for (let i = 0; i < 20000; i++) spin = (spin + i) | 0;
                    globalThis.__fairSpin = spin;
                } else {
                    globalThis.__fairMessage += chunk.toString("utf8");
                    if (globalThis.__fairMessage.includes("quiet-message")) {
                        globalThis.__fairGotQuiet = true;
                    }
                }
            });
        });
        server.listen(0, "127.0.0.1");
        globalThis.__fairServer = server;
        globalThis.__fairPort = server.address().port;
        "#,
    )
    .unwrap();
    let port = ctx.get_global("__fairPort").unwrap().as_f64().unwrap() as u16;

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flood_stop = stop.clone();
    let (connected_tx, connected_rx) = std::sync::mpsc::channel();
    let flood = thread::spawn(move || {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
            return;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
        let _ = connected_tx.send(());
        let block = vec![b'f'; 64 * 1024];
        let deadline = Instant::now() + Duration::from_millis(1000);
        while !flood_stop.load(std::sync::atomic::Ordering::Relaxed) && Instant::now() < deadline {
            let _ = stream.write(&block);
        }
    });
    connected_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("conexão de flood");
    let quiet = thread::spawn(move || {
        thread::sleep(Duration::from_millis(25));
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.write_all(b"quiet-message");
        }
    });

    let started = Instant::now();
    ctx.eval_script(
        r#"
        for (let i = 0; i < 1000 && !globalThis.__fairGotQuiet; i++) {
            __atom_poll_io(5);
        }
        "#,
    )
    .unwrap();
    let elapsed = started.elapsed();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    flood.join().unwrap();
    quiet.join().unwrap();

    let got_quiet = ctx.get_global("__fairGotQuiet").unwrap().as_bool();
    let message = ctx.get_global("__fairMessage").unwrap();
    assert_eq!(got_quiet, Some(true), "socket quieto não foi atendido");
    assert_eq!(
        ctx.format_value(message).unwrap(),
        "quiet-message",
        "mensagem do socket quieto truncada"
    );
    assert!(
        elapsed < Duration::from_millis(450),
        "socket quieto demorou {elapsed:?} enquanto outro socket inundava"
    );
    let _ = ctx.eval_script(
        r#"
        try { globalThis.__fairFloodSocket && globalThis.__fairFloodSocket._forceClose(); } catch (e) {}
        try { globalThis.__fairQuietSocket && globalThis.__fairQuietSocket._forceClose(); } catch (e) {}
        try { globalThis.__fairServer.close(); } catch (e) {}
        "#,
    );
}

#[test]
fn mio_poll_wakes_for_tcp_activity_and_closes_handles() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const net = require("node:net");
        const server = net.createServer((socket) => {
            socket.on("data", (data) => {
                globalThis.__mioRequest = data.toString("utf8");
                socket.end("OK");
                server.close();
            });
        });
        server.listen(0, "127.0.0.1");
        globalThis.__mioPort = server.address().port;
        "#,
    )
    .unwrap();
    let port = ctx.get_global("__mioPort").unwrap().as_f64().unwrap() as u16;

    let (connected_tx, connected_rx) = std::sync::mpsc::channel();
    let client = thread::spawn(move || -> std::io::Result<[u8; 2]> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.write_all(b"PING")?;
        connected_tx.send(()).unwrap();
        let mut response = [0; 2];
        stream.read_exact(&mut response)?;
        Ok(response)
    });

    connected_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let start = Instant::now();
    ctx.eval_script("globalThis.__mioActive = __atom_poll_io(1000);")
        .unwrap();
    let elapsed = start.elapsed();
    assert_eq!(client.join().unwrap().unwrap(), *b"OK");
    let request = ctx.get_global("__mioRequest").unwrap();
    assert_eq!(ctx.format_value(request).unwrap(), "PING");
    assert_eq!(
        ctx.get_global("__mioActive").unwrap().as_bool(),
        Some(false)
    );
    assert!(
        elapsed < Duration::from_millis(900),
        "readiness poll waited for its full timeout: {elapsed:?}"
    );
}

#[test]
fn websocket_client_interoperates_with_loopback_peer() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let count = stream.read(&mut chunk).unwrap();
            assert_ne!(count, 0, "client closed before the handshake");
            request.extend_from_slice(&chunk[..count]);
        }
        let request = String::from_utf8(request).unwrap();
        let key = request
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| value.trim())
            })
            .unwrap();
        let accept_input = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = crate::nd15_19_extras::base64_encode(&crate::nd15_19_extras::sha1(
            accept_input.as_bytes(),
        ));
        write!(
            stream,
            "HTTP/1.1 101 Switching Protocols\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n\r\n"
        )
        .unwrap();

        let mut header = [0; 2];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x81);
        assert_ne!(header[1] & 0x80, 0, "client frames must be masked");
        let length = usize::from(header[1] & 0x7f);
        assert!(length < 126);
        let mut mask_and_payload = vec![0; 4 + length];
        stream.read_exact(&mut mask_and_payload).unwrap();
        for i in 0..length {
            mask_and_payload[4 + i] ^= mask_and_payload[i & 3];
        }
        assert_eq!(&mask_and_payload[4..], b"hello");

        stream
            .write_all(&[
                0x01, 0x02, b'w', b'o', 0x89, 0x01, b'x', 0x80, 0x03, b'r', b'l', b'd',
            ])
            .unwrap();
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x8a, "client must pong to server ping");
        assert_ne!(header[1] & 0x80, 0, "client pong frames must be masked");
        let pong_len = usize::from(header[1] & 0x7f);
        assert_eq!(pong_len, 1);
        let mut pong_data = [0; 5];
        stream.read_exact(&mut pong_data).unwrap();
        assert_eq!(pong_data[4] ^ pong_data[0], b'x');

        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x88);
        assert_ne!(header[1] & 0x80, 0, "client close frames must be masked");
        let close_len = usize::from(header[1] & 0x7f);
        let mut close_data = vec![0; 4 + close_len];
        stream.read_exact(&mut close_data).unwrap();
        stream.write_all(&[0x88, 0x02, 0x03, 0xe8]).unwrap();
    });

    let mut runtime = AtomRuntime::new(None).unwrap();
    install_node_compat(&mut runtime.ctx).unwrap();
    let code = format!(
        r#"
        const ws = new WebSocket("ws://127.0.0.1:{port}/echo");
        ws.on("open", () => ws.send("hello"));
        ws.on("message", (data, isBinary) => {{
            globalThis.__wsClientResult = data + ":" + isBinary;
            ws.close();
        }});
        "#
    );
    runtime.eval_code(&code, false).unwrap();
    peer.join().unwrap();
    let result = runtime.ctx.get_global("__wsClientResult").unwrap();
    assert_eq!(runtime.ctx.format_value(result).unwrap(), "world:false");
}

#[test]
fn websocket_client_interoperates_with_tungstenite_server() {
    use tungstenite::{Message, accept};

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut websocket = accept(stream).unwrap();
        assert_eq!(
            websocket.read().unwrap(),
            Message::Text("hello atom".into())
        );
        websocket
            .send(Message::Text("hello from tungstenite".into()))
            .unwrap();
        assert!(matches!(websocket.read().unwrap(), Message::Close(_)));
    });

    let mut runtime = AtomRuntime::new(None).unwrap();
    install_node_compat(&mut runtime.ctx).unwrap();
    let code = format!(
        r#"
        const ws = new WebSocket("ws://127.0.0.1:{port}/compat");
        ws.on("open", () => ws.send("hello atom"));
        ws.on("message", (data) => {{
            globalThis.__tungsteniteResult = data;
            ws.close();
        }});
        "#
    );
    runtime.eval_code(&code, false).unwrap();
    peer.join().unwrap();
    let result = runtime.ctx.get_global("__tungsteniteResult").unwrap();
    assert_eq!(
        runtime.ctx.format_value(result).unwrap(),
        "hello from tungstenite"
    );
}

#[test]
fn t29_buffer_views_share_memory_and_negative_bounds() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const assert = require("node:assert");
        const base = Buffer.from([1, 2, 3, 4, 5]);
        const slice = base.slice(1, 4);
        const sub = base.subarray(-3, -1);
        slice[0] = 99;
        assert.strictEqual(base[1], 99);
        sub[0] = 77;
        assert.strictEqual(base[2], 77);
        assert.strictEqual(slice.length, 3);
        assert.strictEqual(sub.length, 2);
        const ab = base.buffer;
        assert.strictEqual(ab instanceof ArrayBuffer, true);
        assert.strictEqual(ab.byteLength, 5);
        assert.strictEqual(base.byteOffset, 0);
        assert.strictEqual(slice.byteOffset, 1);
        assert.strictEqual(slice.buffer, base.buffer);
        assert.strictEqual(base.slice(-2).length, 2);
        assert.strictEqual(base.slice(10, 20).length, 0);
        assert.strictEqual(base.slice(3, 1).length, 0);
        const view = Buffer.from(ab, 1, 2);
        view[0] = 88;
        assert.strictEqual(base[1], 88);
        assert.strictEqual(view.byteOffset, 1);
        assert.strictEqual(view.length, 2);
        const u = new Uint8Array(ab);
        assert.strictEqual(u[1], 88);
        u[4] = 66;
        assert.strictEqual(base[4], 66);
        base[0] = 111;
        assert.strictEqual(u[0], 111);
        const fromAb = Buffer.from(ab);
        assert.strictEqual(fromAb.length, 5);
        fromAb[2] = 55;
        assert.strictEqual(base[2], 55);
        globalThis.__t29 = true;
        "#,
    )
    .unwrap();
    assert_eq!(ctx.get_global("__t29").unwrap().as_bool(), Some(true));
}
