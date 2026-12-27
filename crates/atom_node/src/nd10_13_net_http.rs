use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};

use atom_vm::{BuiltinHost, HostError, Value, VmContext, VmError};

#[derive(Default)]
struct NetTables {
    listeners: Vec<Option<TcpListener>>,
    streams: Vec<Option<TcpStream>>,
    udps: Vec<Option<UdpSocket>>,
    outbox: HashMap<usize, Vec<u8>>,
    ending: HashSet<usize>,
    read_buf: Vec<u8>,
}

fn close_stream(tables: &mut NetTables, id: usize) {
    if let Some(slot) = tables.streams.get_mut(id) {
        *slot = None;
    }
    tables.outbox.remove(&id);
    tables.ending.remove(&id);
}

/// Tenta esvaziar o buffer de escrita sem bloquear. Retorna `true` se tudo
/// foi escrito (ou se não há nada pendente).
fn flush_stream(tables: &mut NetTables, id: usize) -> Result<bool, std::io::Error> {
    let empty = match tables.outbox.get_mut(&id) {
        None => true,
        Some(buf) if buf.is_empty() => true,
        Some(buf) => {
            let mut written = 0usize;
            let mut error: Option<std::io::Error> = None;
            {
                let Some(stream) = tables.streams.get_mut(id).and_then(|slot| slot.as_mut()) else {
                    buf.clear();
                    return Ok(true);
                };
                while written < buf.len() {
                    match stream.write(&buf[written..]) {
                        Ok(0) => break,
                        Ok(n) => written += n,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            error = Some(e);
                            break;
                        }
                    }
                }
            }
            if written > 0 {
                buf.drain(..written);
            }
            if let Some(err) = error {
                return Err(err);
            }
            buf.is_empty()
        }
    };
    if empty {
        tables.outbox.remove(&id);
    }
    Ok(empty)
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

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// Formata um instante Unix em IMF-fixdate (RFC 7231), como o `Date` do Node.
pub(crate) fn http_date_from_secs(secs: u64) -> String {
    const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (year, month, day) = civil_from_days(days);
    let wd = WD[(days.rem_euclid(7)) as usize];
    let mon = MON[(month - 1) as usize];
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        wd,
        day,
        mon,
        year,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn http_date_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    http_date_from_secs(secs)
}

/// Requisição HTTP/1.1 validada: `(método, caminho, cabeçalhos, corpo)`.
pub type ParsedHttpRequest = (String, String, Vec<(String, String)>, String);

/// Resultado do parser incremental usado pelo servidor HTTP assíncrono.
pub enum HttpParseOutcome {
    Incomplete,
    Error(String),
    Complete {
        method: String,
        path: String,
        version: String,
        headers: Vec<(String, String)>,
        body: String,
        consumed: usize,
    },
}

/// Tenta interpretar uma requisição HTTP/1.1 sem exigir o corpo completo.
/// Rejeita request smuggling (TE+CL ou múltiplos CL).
pub fn parse_http_incremental(raw: &str) -> HttpParseOutcome {
    let (head_end, sep_len) = if let Some(pos) = raw.find("\r\n\r\n") {
        (pos, 4usize)
    } else if let Some(pos) = raw.find("\n\n") {
        (pos, 2usize)
    } else {
        return HttpParseOutcome::Incomplete;
    };
    let head = &raw[..head_end];
    let body_start = head_end + sep_len;
    let mut lines = head.lines();
    let Some(req_line) = lines.next() else {
        return HttpParseOutcome::Error("400 Bad Request: missing request line".to_string());
    };
    let mut parts = req_line.split_whitespace();
    let Some(method) = parts.next() else {
        return HttpParseOutcome::Error("400 Bad Request: missing method".to_string());
    };
    let Some(path) = parts.next() else {
        return HttpParseOutcome::Error("400 Bad Request: missing path".to_string());
    };
    let Some(version) = parts.next() else {
        return HttpParseOutcome::Error("400 Bad Request: missing version".to_string());
    };
    if !version.starts_with("HTTP/1.") {
        return HttpParseOutcome::Error("400 Bad Request: invalid HTTP version".to_string());
    }

    let mut headers = Vec::new();
    let mut has_cl = false;
    let mut has_te = false;
    let mut cl_val: Option<usize> = None;

    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            return HttpParseOutcome::Error("400 Bad Request: malformed header".to_string());
        };
        if k.chars().any(char::is_whitespace) {
            return HttpParseOutcome::Error(
                "400 Bad Request: whitespace in header name".to_string(),
            );
        }
        let kl = k.to_ascii_lowercase();
        let vt = v.trim().to_string();
        if kl == "content-length" {
            if has_cl {
                return HttpParseOutcome::Error(
                    "400 Bad Request: duplicate Content-Length (smuggling rejected)".to_string(),
                );
            }
            let Ok(parsed) = vt.parse::<usize>() else {
                return HttpParseOutcome::Error(
                    "400 Bad Request: invalid Content-Length".to_string(),
                );
            };
            has_cl = true;
            cl_val = Some(parsed);
        } else if kl == "transfer-encoding" {
            has_te = true;
        }
        headers.push((kl, vt));
    }

    if has_cl && has_te {
        return HttpParseOutcome::Error(
            "400 Bad Request: Transfer-Encoding and Content-Length both present (smuggling rejected)"
                .to_string(),
        );
    }
    if has_te {
        return HttpParseOutcome::Error(
            "400 Bad Request: Transfer-Encoding not supported".to_string(),
        );
    }
    let body_len = cl_val.unwrap_or(0);
    let body_end = body_start.saturating_add(body_len);
    if raw.len() < body_end {
        return HttpParseOutcome::Incomplete;
    }
    let Some(body) = raw.get(body_start..body_end) else {
        return HttpParseOutcome::Error("400 Bad Request: invalid body boundary".to_string());
    };
    HttpParseOutcome::Complete {
        method: method.to_string(),
        path: path.to_string(),
        version: version.to_string(),
        headers,
        body: body.to_string(),
        consumed: body_end,
    }
}

/// Valida uma requisição completa rejeitando request smuggling.
pub fn parse_http_request_strict(raw: &str) -> Result<ParsedHttpRequest, String> {
    match parse_http_incremental(raw) {
        HttpParseOutcome::Complete {
            method,
            path,
            headers,
            body,
            ..
        } => Ok((method, path, headers, body)),
        HttpParseOutcome::Error(msg) => Err(msg),
        HttpParseOutcome::Incomplete => {
            Err("400 Bad Request: incomplete headers or body".to_string())
        }
    }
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
        let v6_listener = if addr_host == "127.0.0.1" || addr_host == "localhost" {
            TcpListener::bind(("::1", local_port)).ok()
        } else {
            None
        };
        let (id, v6_id) = NET.with(|n| {
            let mut t = n.borrow_mut();
            let id = t.listeners.len();
            t.listeners.push(Some(listener));
            let v6_id = if let Some(l6) = v6_listener {
                let vid = t.listeners.len() as isize;
                t.listeners.push(Some(l6));
                vid
            } else {
                -1
            };
            (id, v6_id)
        });
        let json = format!("{{\"id\":{id},\"v6_id\":{v6_id},\"port\":{local_port}}}");
        host.intern_utf8(&json)
    })?;

    ctx.register_global_fn("__atom_tcp_try_accept_one", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(-1.0) as isize;
        if id < 0 {
            return Ok(Value::from_i32(-1));
        }
        let listener = NET.with(|n| {
            n.borrow()
                .listeners
                .get(id as usize)
                .and_then(|o| o.as_ref())
                .and_then(|l| l.try_clone().ok())
        });
        let Some(listener) = listener else {
            return Ok(Value::from_i32(-1));
        };
        let _ = listener.set_nonblocking(true);
        match listener.accept() {
            Ok((stream, _)) => {
                // Sockets aceitos pelo caminho assíncrono continuam não
                // bloqueantes; o event loop faz o polling de leitura/escrita.
                let sid = NET.with(|n| {
                    let mut t = n.borrow_mut();
                    let sid = t.streams.len();
                    t.streams.push(Some(stream));
                    sid
                });
                Ok(Value::from_f64(sid as f64))
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(Value::from_i32(-1)),
            Err(_) => Ok(Value::from_i32(-1)),
        }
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
        let bytes = text.as_bytes();
        let status = NET.with(|n| {
            let mut t = n.borrow_mut();
            if t.streams.get(id).and_then(|o| o.as_ref()).is_none() {
                return Err(HostError::Error("Invalid stream".to_string()));
            }
            let mut written = 0usize;
            let has_pending = t.outbox.get(&id).is_some_and(|b| !b.is_empty());
            if !has_pending {
                let mut error: Option<std::io::Error> = None;
                {
                    let stream = t
                        .streams
                        .get_mut(id)
                        .and_then(|o| o.as_mut())
                        .expect("stream checked");
                    while written < bytes.len() {
                        match stream.write(&bytes[written..]) {
                            Ok(0) => break,
                            Ok(n) => written += n,
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(e) => {
                                error = Some(e);
                                break;
                            }
                        }
                    }
                }
                if let Some(err) = error {
                    close_stream(&mut t, id);
                    return Err(HostError::Error(format!("write error: {err}")));
                }
                if written == bytes.len() {
                    t.outbox.remove(&id);
                    return Ok(1);
                }
            }
            t.outbox
                .entry(id)
                .or_default()
                .extend_from_slice(&bytes[written..]);
            match flush_stream(&mut t, id) {
                Ok(true) => Ok(1),
                Ok(false) => Ok(0),
                Err(e) => {
                    close_stream(&mut t, id);
                    Err(HostError::Error(format!("write error: {e}")))
                }
            }
        })?;
        Ok(Value::from_i32(status))
    })?;

    ctx.register_global_fn("__atom_tcp_try_flush", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let status = NET.with(|n| {
            let mut t = n.borrow_mut();
            match flush_stream(&mut t, id) {
                Ok(true) => {
                    if t.ending.remove(&id) {
                        close_stream(&mut t, id);
                    }
                    1
                }
                Ok(false) => 0,
                Err(_) => {
                    close_stream(&mut t, id);
                    -1
                }
            }
        });
        Ok(Value::from_i32(status))
    })?;

    ctx.register_global_fn("__atom_tcp_end", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let status = NET.with(|n| {
            let mut t = n.borrow_mut();
            match flush_stream(&mut t, id) {
                Ok(true) => {
                    close_stream(&mut t, id);
                    1
                }
                Ok(false) => {
                    t.ending.insert(id);
                    0
                }
                Err(_) => {
                    close_stream(&mut t, id);
                    -1
                }
            }
        });
        Ok(Value::from_i32(status))
    })?;

    ctx.register_global_fn("__atom_tcp_try_read", 1, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        const MAX: usize = 65536;
        let outcome: Result<Option<String>, String> = NET.with(|n| {
            let mut t = n.borrow_mut();
            if t.streams.get(id).and_then(|o| o.as_ref()).is_none() {
                return Ok(Some(String::new()));
            }
            let mut buf = std::mem::take(&mut t.read_buf);
            if buf.len() < MAX {
                buf.resize(MAX, 0);
            }
            let read = {
                let stream = t
                    .streams
                    .get_mut(id)
                    .and_then(|o| o.as_mut())
                    .expect("stream checked");
                loop {
                    match stream.read(&mut buf[..MAX]) {
                        Ok(0) => break Ok(Some(String::new())),
                        Ok(n) => {
                            break Ok(Some(String::from_utf8_lossy(&buf[..n]).into_owned()));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break Ok(None),
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => break Err(format!("read error: {e}")),
                    }
                }
            };
            t.read_buf = buf;
            read
        });
        match outcome {
            Ok(Some(text)) => host.intern_utf8(&text),
            Ok(None) => Ok(Value::NULL),
            Err(e) => Err(HostError::Error(e)),
        }
    })?;

    ctx.register_global_fn("__atom_tcp_read", 1, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        const MAX: usize = 8192;
        let outcome: Result<String, String> = NET.with(|n| {
            let mut t = n.borrow_mut();
            if t.streams.get(id).and_then(|o| o.as_ref()).is_none() {
                return Err("Invalid stream".to_string());
            }
            let mut buf = std::mem::take(&mut t.read_buf);
            if buf.len() < MAX {
                buf.resize(MAX, 0);
            }
            let read = {
                let stream = t
                    .streams
                    .get_mut(id)
                    .and_then(|o| o.as_mut())
                    .expect("stream checked");
                stream.read(&mut buf[..MAX])
            };
            let text = match read {
                Ok(n) => Ok(String::from_utf8_lossy(&buf[..n]).into_owned()),
                Err(e) => Err(format!("read error: {e}")),
            };
            t.read_buf = buf;
            text
        });
        let text = outcome.map_err(HostError::Error)?;
        host.intern_utf8(&text)
    })?;

    ctx.register_global_fn("__atom_tcp_close", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        NET.with(|n| {
            close_stream(&mut n.borrow_mut(), id);
        });
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_http_date", 0, |host, _this, _args| {
        let date = http_date_now();
        host.intern_utf8(&date)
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

    ctx.register_global_fn("__atom_http_try_parse", 1, |host, _this, args| {
        let raw = str_arg(host, args, 0)?;
        let json = match parse_http_incremental(&raw) {
            HttpParseOutcome::Incomplete => "{\"status\":\"incomplete\"}".to_string(),
            HttpParseOutcome::Error(message) => {
                format!("{{\"status\":\"error\",\"message\":{message:?}}}")
            }
            HttpParseOutcome::Complete {
                method,
                path,
                version,
                headers,
                body,
                consumed,
            } => {
                let hdrs = headers
                    .iter()
                    .map(|(k, v)| format!("{:?}:{:?}", k, v))
                    .collect::<Vec<_>>()
                    .join(",");
                format!(
                    "{{\"status\":\"complete\",\"method\":{method:?},\"url\":{path:?},\"version\":{version:?},\"headers\":{{{hdrs}}},\"body\":{body:?},\"consumed\":{consumed}}}"
                )
            }
        };
        host.intern_utf8(&json)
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
        function socketText(data) {
            return Buffer.isBuffer(data) ? data.toString("utf8") : String(data);
        }
        class NetSocket extends EventEmitter {
            constructor(id, blocking) {
                super();
                this._id = id;
                this._blocking = !!blocking;
                this._closed = false;
                this._ending = false;
                this._needsFlush = false;
                this._dataHandler = null;
                this._eofHandler = null;
            }
            write(data) {
                if (this._closed) return false;
                try {
                    const status = __atom_tcp_write(this._id, socketText(data));
                    this._needsFlush = status === 0;
                    return true;
                } catch (e) {
                    this._forceClose();
                    return false;
                }
            }
            readOnce() {
                const txt = __atom_tcp_read(this._id);
                if (txt.length > 0) this.emit("data", Buffer.from(txt, "utf8"));
                return txt;
            }
            _pump() {
                while (!this._closed) {
                    let chunk;
                    try { chunk = __atom_tcp_try_read(this._id); }
                    catch (e) { this._forceClose(); return; }
                    if (chunk === null) break;
                    if (chunk === "") { this._forceClose(); return; }
                    if (this._dataHandler) {
                        try { this._dataHandler(chunk); }
                        catch (e) { this._forceClose(); return; }
                    } else {
                        this.emit("data", Buffer.from(chunk, "utf8"));
                    }
                }
                if (!this._closed && (this._needsFlush || this._ending)) this._flush();
            }
            _flush() {
                if (this._closed || (!this._needsFlush && !this._ending)) return;
                let status;
                try { status = __atom_tcp_try_flush(this._id); }
                catch (e) { this._forceClose(); return; }
                if (status === 1) {
                    this._needsFlush = false;
                    if (this._ending) this._finishClose();
                } else if (status < 0) {
                    this._forceClose();
                }
            }
            _pumpBlockingOnce() {
                if (this._closed) return;
                let txt;
                try { txt = __atom_tcp_read(this._id); }
                catch (e) { this._forceClose(); return; }
                if (!txt || txt.length === 0) { this._forceClose(); return; }
                if (this._dataHandler) {
                    try { this._dataHandler(txt); }
                    catch (e) { this._forceClose(); }
                }
            }
            _notifyClose() {
                const h = this._eofHandler;
                this._eofHandler = null;
                this._dataHandler = null;
                if (h) { try { h(); } catch (e) {} }
            }
            _finishClose() {
                if (this._closed) return;
                this._closed = true;
                __atom_tcp_close(this._id);
                if (this._events && this._events.close) this.emit("close");
                this._notifyClose();
            }
            _forceClose() {
                if (this._closed) return;
                this._closed = true;
                __atom_tcp_close(this._id);
                if (this._events && this._events.close) this.emit("close");
                this._notifyClose();
            }
            end(data) {
                if (this._closed) return;
                if (data !== undefined && data !== null) this.write(data);
                if (this._closed) return;
                this._ending = true;
                let status;
                try { status = __atom_tcp_end(this._id); }
                catch (e) { this._forceClose(); return; }
                if (status === 1) this._finishClose();
                else if (status < 0) this._forceClose();
            }
            destroy() { this._forceClose(); }
        }
        globalThis.__atom_active_servers = globalThis.__atom_active_servers || [];
        globalThis.__atom_active_sockets = globalThis.__atom_active_sockets || [];
        globalThis.__atom_poll_io = () => {
            for (const s of globalThis.__atom_active_servers.slice()) {
                try { s._pollAccepts(); } catch (e) {}
            }
            const socks = globalThis.__atom_active_sockets;
            for (let i = 0; i < socks.length; i++) {
                const sock = socks[i];
                if (!sock._closed) {
                    try { sock._pump(); } catch (e) { sock._forceClose(); }
                }
            }
            let w = 0;
            for (let i = 0; i < socks.length; i++) {
                if (!socks[i]._closed) socks[w++] = socks[i];
            }
            socks.length = w;
            return globalThis.__atom_active_servers.length > 0 || socks.length > 0;
        };
        globalThis.__atom_poll_servers = () => { globalThis.__atom_poll_io(); };
        globalThis.__atom_close_all_servers = () => {
            for (const s of globalThis.__atom_active_servers.splice(0)) {
                try { s.close(); } catch (e) {}
            }
            for (const sock of globalThis.__atom_active_sockets.splice(0)) {
                try { sock._forceClose(); } catch (e) {}
            }
        };
        class NetServer extends EventEmitter {
            constructor(onConn) {
                super();
                if (typeof onConn === "function") this.on("connection", onConn);
                this._id = -1;
                this._v6_id = -1;
                this._port = 0;
            }
            listen(port, host, cb) {
                if (typeof host === "function") { cb = host; host = "127.0.0.1"; }
                const info = JSON.parse(__atom_tcp_listen(host || "127.0.0.1", port || 0));
                this._id = info.id;
                this._v6_id = info.v6_id ?? -1;
                this._port = info.port;
                globalThis.__atom_active_servers.push(this);
                if (typeof cb === "function") cb();
                return this;
            }
            _pollAccepts() {
                for (const lid of [this._id, this._v6_id]) {
                    if (lid < 0) continue;
                    while (true) {
                        const sid = __atom_tcp_try_accept_one(lid);
                        if (sid < 0) break;
                        const sock = new NetSocket(sid, false);
                        globalThis.__atom_active_sockets.push(sock);
                        this.emit("connection", sock);
                    }
                }
            }
            address() { return { port: this._port, family: "IPv4", address: "127.0.0.1" }; }
            acceptOne() {
                const sid = __atom_tcp_accept_one(this._id);
                const sock = new NetSocket(sid, true);
                this.emit("connection", sock);
                return sock;
            }
            close(cb) {
                const idx = globalThis.__atom_active_servers.indexOf(this);
                if (idx >= 0) globalThis.__atom_active_servers.splice(idx, 1);
                if (this._id >= 0) __atom_tcp_close_listener(this._id);
                if (this._v6_id >= 0) __atom_tcp_close_listener(this._v6_id);
                this._id = -1;
                this._v6_id = -1;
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
            connect: (port, host) => new NetSocket(__atom_tcp_connect(host || "127.0.0.1", port), true),
            createConnection: (port, host) => new NetSocket(__atom_tcp_connect(host || "127.0.0.1", port), true),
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
            connect: (opts) => new NetSocket(__atom_tcp_connect((opts && opts.host) || "127.0.0.1", opts && opts.port), true),
            TLSSocket: NetSocket,
        };

        // ND-12: http, https, fetch
        class IncomingMessage extends EventEmitter {
            constructor(parsed, sock) {
                super();
                this.method = parsed.method;
                this.url = parsed.url;
                this.headers = parsed.headers || {};
                this.body = parsed.body;
                this.statusCode = 200;
                this.httpVersion = "1.1";
                this.httpVersionMajor = 1;
                this.httpVersionMinor = 1;
                this.complete = true;
                this.socket = sock || null;
                this.connection = sock || null;
            }
            resume() { return this; }
            pause() { return this; }
            pipe(dest) { return dest; }
        }
        class ServerResponse extends EventEmitter {
            constructor(sock, keepAlive) {
                super();
                this._sock = sock;
                this._keepAlive = keepAlive !== false;
                this.statusCode = 200;
                this.statusMessage = undefined;
                this._headers = {};
                this._chunks = null;
                this.headersSent = false;
                this.finished = false;
                this.writableEnded = false;
            }
            setHeader(k, v) {
                const name = typeof k === "string" ? k.toLowerCase() : String(k).toLowerCase();
                this._headers[name] = typeof v === "string" ? v : String(v);
            }
            getHeader(k) { return this._headers[typeof k === "string" ? k.toLowerCase() : String(k).toLowerCase()]; }
            getHeaders() { return Object.assign({}, this._headers); }
            hasHeader(k) { return Object.prototype.hasOwnProperty.call(this._headers, typeof k === "string" ? k.toLowerCase() : String(k).toLowerCase()); }
            removeHeader(k) { delete this._headers[typeof k === "string" ? k.toLowerCase() : String(k).toLowerCase()]; }
            setTimeout() { return this; }
            writeHead(code, msg, headers) {
                this.statusCode = code;
                if (typeof msg === "string") {
                    this.statusMessage = msg;
                } else if (msg && typeof msg === "object") {
                    headers = msg;
                }
                if (headers) for (const k of Object.keys(headers)) this.setHeader(k, headers[k]);
                return this;
            }
            write(chunk) {
                if (chunk !== undefined && chunk !== null) {
                    if (!this._chunks) this._chunks = [];
                    this._chunks.push(Buffer.isBuffer(chunk) ? chunk.toString("utf8") : String(chunk));
                }
                return true;
            }
            end(body, encoding, cb) {
                if (typeof body === "function") { cb = body; body = undefined; }
                else if (typeof encoding === "function") { cb = encoding; }
                let payload = !this._chunks || this._chunks.length === 0 ? "" : this._chunks.join("");
                if (body !== undefined && body !== null) {
                    if (typeof body === "string") payload += body;
                    else if (Buffer.isBuffer(body)) payload += body.toString("utf8");
                    else if (body instanceof Uint8Array) payload += Buffer.from(body).toString("utf8");
                    else payload += String(body);
                }
                const headers = this._headers;
                if (!headers["content-length"]) {
                    headers["content-length"] = typeof payload === "string" && payload.length < 128
                        ? String(__atom_utf8_byte_length(payload))
                        : String(Buffer.byteLength(payload, "utf8"));
                }
                const requestedConn = headers["connection"] ? String(headers["connection"]).toLowerCase() : "";
                const keepAlive = this._keepAlive && requestedConn !== "close";
                if (!headers["date"]) headers["date"] = __atom_http_date();
                if (!headers["connection"]) {
                    headers["connection"] = keepAlive ? "keep-alive" : "close";
                }
                if (keepAlive && !headers["keep-alive"]) headers["keep-alive"] = "timeout=5";
                let raw = "HTTP/1.1 " + this.statusCode + " " + (this.statusMessage || "OK") + "\r\n";
                for (const k of Object.keys(headers)) raw += k + ": " + headers[k] + "\r\n";
                raw += "\r\n" + payload;
                this.headersSent = true;
                this.finished = true;
                this.writableEnded = true;
                if (this._sock) {
                    if (keepAlive) this._sock.write(raw);
                    else this._sock.end(raw);
                }
                if (this._events && this._events.finish) this.emit("finish");
                if (typeof cb === "function") cb();
                return this;
            }
        }
        const httpMod = {
            METHODS: ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"],
            STATUS_CODES: { 200: "OK", 201: "Created", 400: "Bad Request", 404: "Not Found", 500: "Internal Server Error" },
            parseRequestStrict: (raw) => JSON.parse(__atom_http_parse_strict(String(raw))),
            createServer: (handler) => {
                const srv = new NetServer((sock) => {
                    const conn = {
                        buffer: "",
                        closed: false,
                        onData(chunk) {
                            if (this.closed) return;
                            this.buffer += chunk;
                            this.process();
                        },
                        onClose() {
                            this.closed = true;
                            this.buffer = "";
                        },
                        process() {
                            while (!this.closed) {
                                const outcome = JSON.parse(__atom_http_try_parse(this.buffer));
                                if (outcome.status === "incomplete") return;
                                if (outcome.status === "error") {
                                    this.closed = true;
                                    try { sock.end("HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\ndate: " + __atom_http_date() + "\r\nconnection: close\r\n\r\n"); } catch (e) {}
                                    return;
                                }
                                this.buffer = this.buffer.slice(outcome.consumed);
                                const connHeader = outcome.headers && outcome.headers.connection ? String(outcome.headers.connection).toLowerCase() : "";
                                const keepAlive = outcome.version === "HTTP/1.1" ? !connHeader.includes("close") : connHeader.includes("keep-alive");
                                const req = new IncomingMessage(outcome, sock);
                                const res = new ServerResponse(sock, keepAlive);
                                req.res = res;
                                res.req = req;
                                try {
                                    if (typeof handler === "function") handler(req, res);
                                    else { res.statusCode = 404; res.end(); }
                                } catch (e) {
                                    try { res.statusCode = 500; res.end("Internal Server Error"); } catch (e2) {}
                                    return;
                                }
                                if (!res.finished) return;
                                if (!keepAlive) { this.closed = true; return; }
                            }
                        },
                    };
                    sock._dataHandler = (chunk) => conn.onData(chunk);
                    sock._eofHandler = () => conn.onClose();
                    if (sock._blocking) sock._pumpBlockingOnce();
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
