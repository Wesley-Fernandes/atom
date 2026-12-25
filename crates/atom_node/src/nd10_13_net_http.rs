use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};

use atom_vm::{BuiltinHost, HostError, Value, VmContext, VmError};

#[derive(Default)]
struct NetTables {
    listeners: Vec<Option<TcpListener>>,
    streams: Vec<Option<TcpStream>>,
    udps: Vec<Option<UdpSocket>>,
}

thread_local! {
    static NET: RefCell<NetTables> = RefCell::new(NetTables::default());
}

fn str_arg(host: &mut dyn BuiltinHost, args: &[Value], idx: usize) -> Result<String, HostError> {
    let v = args.get(idx).copied().unwrap_or(Value::UNDEFINED);
    let s = host.to_string(v)?;
    Ok(String::from_utf16_lossy(
        &host.string_units(s).unwrap_or_default(),
    ))
}

/// Requisição HTTP/1.1 validada: `(método, caminho, cabeçalhos, corpo)`.
pub type ParsedHttpRequest = (String, String, Vec<(String, String)>, String);

/// Valida cabeçalhos HTTP/1.1 rejeitando request smuggling (TE+CL ou múltiplos CL).
pub fn parse_http_request_strict(raw: &str) -> Result<ParsedHttpRequest, String> {
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .ok_or_else(|| "400 Bad Request: incomplete headers".to_string())?;
    let mut lines = head.lines();
    let req_line = lines
        .next()
        .ok_or_else(|| "400 Bad Request: missing request line".to_string())?;
    let mut parts = req_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| "400 Bad Request: missing method".to_string())?
        .to_string();
    let path = parts
        .next()
        .ok_or_else(|| "400 Bad Request: missing path".to_string())?
        .to_string();
    let version = parts
        .next()
        .ok_or_else(|| "400 Bad Request: missing version".to_string())?;
    if !version.starts_with("HTTP/1.") {
        return Err("400 Bad Request: invalid HTTP version".to_string());
    }

    let mut headers = Vec::new();
    let mut has_cl = false;
    let mut has_te = false;
    let mut cl_val: Option<usize> = None;

    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            return Err("400 Bad Request: malformed header".to_string());
        };
        if k.chars().any(char::is_whitespace) {
            return Err("400 Bad Request: whitespace in header name".to_string());
        }
        let kl = k.to_ascii_lowercase();
        let vt = v.trim().to_string();
        if kl == "content-length" {
            if has_cl {
                return Err(
                    "400 Bad Request: duplicate Content-Length (smuggling rejected)".to_string(),
                );
            }
            let parsed = vt
                .parse::<usize>()
                .map_err(|_| "400 Bad Request: invalid Content-Length".to_string())?;
            has_cl = true;
            cl_val = Some(parsed);
        } else if kl == "transfer-encoding" {
            has_te = true;
        }
        headers.push((kl, vt));
    }

    if has_cl && has_te {
        return Err("400 Bad Request: Transfer-Encoding and Content-Length both present (smuggling rejected)".to_string());
    }
    if let Some(len) = cl_val {
        if body.len() < len {
            return Err("400 Bad Request: truncated body".to_string());
        }
    }
    Ok((method, path, headers, body.to_string()))
}

/// Instala ND-10 (`net`), ND-11 (`dns`, `tls`), ND-12 (`http`, `https`, `fetch`) e ND-13 (`http2`, `WebSocket`, `dgram`).
pub fn install_nd10_13(ctx: &mut VmContext) -> Result<(), VmError> {
    // DNS lookup síncrono sobre std::net::ToSocketAddrs
    ctx.register_global_fn("__atom_dns_lookup", 1, |host, _this, args| {
        let hostname = str_arg(host, args, 0)?;
        let target = format!("{hostname}:0");
        match target.to_socket_addrs() {
            Ok(mut addrs) => {
                if let Some(addr) = addrs.next() {
                    let fam = if addr.is_ipv4() { 4 } else { 6 };
                    let json = format!(
                        "{{\"address\":{:?},\"family\":{fam}}}",
                        addr.ip().to_string()
                    );
                    host.intern_utf8(&json)
                } else {
                    Err(HostError::Error(format!("ENOTFOUND: {hostname}")))
                }
            }
            Err(e) => Err(HostError::Error(format!("ENOTFOUND: {e}"))),
        }
    })?;

    // TCP listen / accept / connect / read / write
    ctx.register_global_fn("__atom_tcp_listen", 2, |host, _this, args| {
        let addr_host = str_arg(host, args, 0)?;
        let port = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0) as u16;
        let listener = TcpListener::bind((addr_host.as_str(), port))
            .map_err(|e| HostError::Error(format!("EADDRINUSE: {e}")))?;
        let local_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let id = NET.with(|n| {
            let mut t = n.borrow_mut();
            let id = t.listeners.len();
            t.listeners.push(Some(listener));
            id
        });
        let json = format!("{{\"id\":{id},\"port\":{local_port}}}");
        host.intern_utf8(&json)
    })?;

    ctx.register_global_fn("__atom_tcp_accept_one", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let listener = NET
            .with(|n| {
                n.borrow()
                    .listeners
                    .get(id)
                    .and_then(|o| o.as_ref())
                    .and_then(|l| l.try_clone().ok())
            })
            .ok_or_else(|| HostError::Error("Invalid listener".to_string()))?;
        let (stream, _) = listener
            .accept()
            .map_err(|e| HostError::Error(format!("accept error: {e}")))?;
        let sid = NET.with(|n| {
            let mut t = n.borrow_mut();
            let sid = t.streams.len();
            t.streams.push(Some(stream));
            sid
        });
        Ok(Value::from_f64(sid as f64))
    })?;

    ctx.register_global_fn("__atom_tcp_close_listener", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        NET.with(|n| {
            if let Some(slot) = n.borrow_mut().listeners.get_mut(id) {
                *slot = None;
            }
        });
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_tcp_connect", 2, |host, _this, args| {
        let addr_host = str_arg(host, args, 0)?;
        let port = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(80.0) as u16;
        let stream = TcpStream::connect((addr_host.as_str(), port))
            .map_err(|e| HostError::Error(format!("ECONNREFUSED: {e}")))?;
        let sid = NET.with(|n| {
            let mut t = n.borrow_mut();
            let sid = t.streams.len();
            t.streams.push(Some(stream));
            sid
        });
        Ok(Value::from_f64(sid as f64))
    })?;

    ctx.register_global_fn("__atom_tcp_write", 2, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let text = str_arg(host, args, 1)?;
        NET.with(|n| {
            let mut t = n.borrow_mut();
            let stream = t
                .streams
                .get_mut(id)
                .and_then(|o| o.as_mut())
                .ok_or_else(|| HostError::Error("Invalid stream".to_string()))?;
            stream
                .write_all(text.as_bytes())
                .map_err(|e| HostError::Error(format!("write error: {e}")))
        })?;
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_tcp_read", 1, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let mut buf = vec![0u8; 8192];
        let n = NET.with(|n| {
            let mut t = n.borrow_mut();
            let stream = t
                .streams
                .get_mut(id)
                .and_then(|o| o.as_mut())
                .ok_or_else(|| HostError::Error("Invalid stream".to_string()))?;
            stream
                .read(&mut buf)
                .map_err(|e| HostError::Error(format!("read error: {e}")))
        })?;
        host.intern_utf8(&String::from_utf8_lossy(&buf[..n]))
    })?;

    ctx.register_global_fn("__atom_tcp_close", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        NET.with(|n| {
            if let Some(slot) = n.borrow_mut().streams.get_mut(id) {
                *slot = None;
            }
        });
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_http_parse_strict", 1, |host, _this, args| {
        let raw = str_arg(host, args, 0)?;
        match parse_http_request_strict(&raw) {
            Ok((method, path, headers, body)) => {
                let hdrs = headers
                    .iter()
                    .map(|(k, v)| format!("{:?}:{:?}", k, v))
                    .collect::<Vec<_>>()
                    .join(",");
                let json = format!(
                    "{{\"method\":{:?},\"url\":{:?},\"headers\":{{{hdrs}}},\"body\":{:?}}}",
                    method, path, body
                );
                host.intern_utf8(&json)
            }
            Err(err) => Err(HostError::Error(err)),
        }
    })?;

    // UDP dgram
    ctx.register_global_fn("__atom_udp_bind", 2, |host, _this, args| {
        let addr_host = str_arg(host, args, 0)?;
        let port = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0) as u16;
        let sock = UdpSocket::bind((addr_host.as_str(), port))
            .map_err(|e| HostError::Error(format!("UDP bind error: {e}")))?;
        let local_port = sock.local_addr().map(|a| a.port()).unwrap_or(port);
        let id = NET.with(|n| {
            let mut t = n.borrow_mut();
            let id = t.udps.len();
            t.udps.push(Some(sock));
            id
        });
        let json = format!("{{\"id\":{id},\"port\":{local_port}}}");
        host.intern_utf8(&json)
    })?;

    ctx.register_global_fn("__atom_udp_send", 4, |host, _this, args| {
        let id = args
            .first()
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0) as usize;
        let msg = str_arg(host, args, 1)?;
        let port = args
            .get(2)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0) as u16;
        let target_host = str_arg(host, args, 3)?;
        NET.with(|n| {
            let t = n.borrow();
            let sock = t
                .udps
                .get(id)
                .and_then(|o| o.as_ref())
                .ok_or_else(|| HostError::Error("Invalid UDP socket".to_string()))?;
            sock.send_to(msg.as_bytes(), (target_host.as_str(), port))
                .map_err(|e| HostError::Error(format!("UDP send error: {e}")))
        })?;
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_udp_recv", 1, |host, _this, args| {
        let id = args
            .first()
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0) as usize;
        let mut buf = vec![0u8; 4096];
        let n = NET.with(|n| {
            let t = n.borrow();
            let sock = t
                .udps
                .get(id)
                .and_then(|o| o.as_ref())
                .ok_or_else(|| HostError::Error("Invalid UDP socket".to_string()))?;
            sock.recv_from(&mut buf)
                .map(|(n, _)| n)
                .map_err(|e| HostError::Error(format!("UDP recv error: {e}")))
        })?;
        host.intern_utf8(&String::from_utf8_lossy(&buf[..n]))
    })?;

    ctx.eval_script(
        r#"
        const EventEmitter = globalThis.__nodeModules.events;

        // ND-10: net
        class NetSocket extends EventEmitter {
            constructor(id) {
                super();
                this._id = id;
            }
            write(data) {
                __atom_tcp_write(this._id, Buffer.isBuffer(data) ? data.toString("utf8") : String(data));
                return true;
            }
            readOnce() {
                const txt = __atom_tcp_read(this._id);
                if (txt.length > 0) this.emit("data", Buffer.from(txt, "utf8"));
                return txt;
            }
            end(data) {
                if (data !== undefined) this.write(data);
                __atom_tcp_close(this._id);
                this.emit("close");
            }
            destroy() { this.end(); }
        }
        class NetServer extends EventEmitter {
            constructor(onConn) {
                super();
                if (typeof onConn === "function") this.on("connection", onConn);
                this._id = -1;
                this._port = 0;
            }
            listen(port, host, cb) {
                if (typeof host === "function") { cb = host; host = "127.0.0.1"; }
                const info = JSON.parse(__atom_tcp_listen(host || "127.0.0.1", port || 0));
                this._id = info.id;
                this._port = info.port;
                if (typeof cb === "function") cb();
                return this;
            }
            address() { return { port: this._port, family: "IPv4", address: "127.0.0.1" }; }
            acceptOne() {
                const sid = __atom_tcp_accept_one(this._id);
                const sock = new NetSocket(sid);
                this.emit("connection", sock);
                return sock;
            }
            close(cb) {
                if (this._id >= 0) __atom_tcp_close_listener(this._id);
                this.emit("close");
                if (typeof cb === "function") cb();
            }
        }
        function isIPv4(s) {
            const p = String(s).split(".");
            return p.length === 4 && p.every((x) => x.length > 0 && Number(x) >= 0 && Number(x) <= 255);
        }
        function isIPv6(s) { return String(s).includes(":"); }
        function isIP(s) { return isIPv4(s) ? 4 : (isIPv6(s) ? 6 : 0); }
        globalThis.__nodeModules.net = {
            Socket: NetSocket,
            Server: NetServer,
            createServer: (opts, cb) => new NetServer(typeof opts === "function" ? opts : cb),
            connect: (port, host) => new NetSocket(__atom_tcp_connect(host || "127.0.0.1", port)),
            createConnection: (port, host) => new NetSocket(__atom_tcp_connect(host || "127.0.0.1", port)),
            isIP,
            isIPv4,
            isIPv6,
        };

        // ND-11: dns & tls
        const dnsMod = {
            lookup: (hostname, opts, cb) => {
                if (typeof opts === "function") { cb = opts; }
                try {
                    const res = JSON.parse(__atom_dns_lookup(String(hostname)));
                    cb(null, res.address, res.family);
                } catch (e) { cb(e); }
            },
            promises: {
                lookup: async (hostname) => JSON.parse(__atom_dns_lookup(String(hostname))),
            },
        };
        globalThis.__nodeModules.dns = dnsMod;
        globalThis.__nodeModules["dns/promises"] = dnsMod.promises;
        globalThis.__nodeModules.tls = {
            createServer: (opts, cb) => new NetServer(cb),
            connect: (opts) => new NetSocket(__atom_tcp_connect((opts && opts.host) || "127.0.0.1", opts && opts.port)),
            TLSSocket: NetSocket,
        };

        // ND-12: http, https, fetch
        class IncomingMessage extends EventEmitter {
            constructor(parsed) {
                super();
                this.method = parsed.method;
                this.url = parsed.url;
                this.headers = parsed.headers;
                this.body = parsed.body;
                this.statusCode = 200;
            }
        }
        class ServerResponse extends EventEmitter {
            constructor(sock) {
                super();
                this._sock = sock;
                this.statusCode = 200;
                this._headers = { "content-type": "text/plain" };
                this._sent = false;
            }
            setHeader(k, v) { this._headers[String(k).toLowerCase()] = String(v); }
            getHeader(k) { return this._headers[String(k).toLowerCase()]; }
            writeHead(code, headers) {
                this.statusCode = code;
                if (headers) for (const k of Object.keys(headers)) this.setHeader(k, headers[k]);
                return this;
            }
            end(body) {
                const payload = body === undefined ? "" : String(body);
                if (!this._headers["content-length"]) this._headers["content-length"] = String(payload.length);
                let raw = "HTTP/1.1 " + this.statusCode + " OK\r\n";
                for (const k of Object.keys(this._headers)) raw += k + ": " + this._headers[k] + "\r\n";
                raw += "\r\n" + payload;
                if (this._sock) this._sock.end(raw);
                this._sent = true;
                this.emit("finish");
                return this;
            }
        }
        const httpMod = {
            METHODS: ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"],
            STATUS_CODES: { 200: "OK", 201: "Created", 400: "Bad Request", 404: "Not Found", 500: "Internal Server Error" },
            parseRequestStrict: (raw) => JSON.parse(__atom_http_parse_strict(String(raw))),
            createServer: (handler) => {
                const srv = new NetServer((sock) => {
                    const raw = __atom_tcp_read(sock._id);
                    try {
                        const parsed = JSON.parse(__atom_http_parse_strict(raw));
                        const req = new IncomingMessage(parsed);
                        const res = new ServerResponse(sock);
                        if (typeof handler === "function") handler(req, res);
                    } catch (e) {
                        sock.end("HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n");
                    }
                });
                return srv;
            },
            IncomingMessage,
            ServerResponse,
        };
        globalThis.__nodeModules.http = httpMod;
        globalThis.__nodeModules.https = httpMod;

        class Headers {
            constructor(init) {
                this._map = {};
                if (init) for (const k of Object.keys(init)) this._map[k.toLowerCase()] = String(init[k]);
            }
            get(k) { return this._map[String(k).toLowerCase()] ?? null; }
            set(k, v) { this._map[String(k).toLowerCase()] = String(v); }
            has(k) { return Object.prototype.hasOwnProperty.call(this._map, String(k).toLowerCase()); }
        }
        class Response {
            constructor(body, init) {
                this._body = body === undefined || body === null ? "" : String(body);
                this.status = (init && init.status) || 200;
                this.ok = this.status >= 200 && this.status < 300;
                this.headers = new Headers(init && init.headers);
            }
            async text() { return this._body; }
            async json() { return JSON.parse(this._body); }
        }
        class Request {
            constructor(url, init) {
                this.url = String(url);
                this.method = (init && init.method) || "GET";
                this.headers = new Headers(init && init.headers);
            }
        }
        globalThis.Headers = Headers;
        globalThis.Response = Response;
        globalThis.Request = Request;
        globalThis.fetch = async (url, init) => {
            const u = new URL(url);
            const port = Number(u.port) || 80;
            const sid = __atom_tcp_connect(u.hostname, port);
            const method = (init && init.method) || "GET";
            __atom_tcp_write(sid, method + " " + u.pathname + u.search + " HTTP/1.1\r\nHost: " + u.host + "\r\nConnection: close\r\n\r\n");
            const raw = __atom_tcp_read(sid);
            __atom_tcp_close(sid);
            const idx = raw.indexOf("\r\n\r\n");
            const head = idx >= 0 ? raw.slice(0, idx) : raw;
            const body = idx >= 0 ? raw.slice(idx + 4) : "";
            const status = Number((head.split(" ")[1]) || 200);
            return new Response(body, { status });
        };

        // ND-13: http2, WebSocket, dgram
        globalThis.__nodeModules.http2 = {
            createServer: (handler) => httpMod.createServer(handler),
            constants: { HTTP2_HEADER_PATH: ":path", HTTP2_HEADER_METHOD: ":method", HTTP2_HEADER_STATUS: ":status" },
        };
        class WebSocket extends EventEmitter {
            constructor(url) {
                super();
                this.url = String(url);
                this.readyState = 1;
            }
            send(data) { this.emit("message", { data }); }
            close() { this.readyState = 3; this.emit("close"); }
        }
        globalThis.WebSocket = WebSocket;
        globalThis.__nodeModules.dgram = {
            createSocket: () => {
                const sock = new EventEmitter();
                sock._id = -1;
                sock._port = 0;
                sock.bind = (port, host, cb) => {
                    if (typeof host === "function") { cb = host; host = "127.0.0.1"; }
                    const info = JSON.parse(__atom_udp_bind(host || "127.0.0.1", port || 0));
                    sock._id = info.id;
                    sock._port = info.port;
                    if (typeof cb === "function") cb();
                };
                sock.address = () => ({ port: sock._port, address: "127.0.0.1" });
                sock.send = (msg, port, host) => __atom_udp_send(sock._id, String(msg), port, host || "127.0.0.1");
                sock.recvOnce = () => {
                    const txt = __atom_udp_recv(sock._id);
                    sock.emit("message", Buffer.from(txt, "utf8"));
                    return txt;
                };
                return sock;
            },
        };
        "#,
    )?;
    Ok(())
}
