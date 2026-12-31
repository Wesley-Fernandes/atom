use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpStream as StdTcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

use atom_objects::PropertyKey;
use atom_vm::{BuiltinHost, HostError, Value, VmContext, VmError};
use mio::net::{TcpListener, TcpStream};
use mio::{Events, Interest, Poll, Token};

/// Bit usado para distinguir tokens de streams dos tokens de listeners.
const STREAM_TOKEN_FLAG: usize = 1usize << (usize::BITS - 1);

struct NetTables {
    listeners: Vec<Option<TcpListener>>,
    streams: Vec<Option<TcpStream>>,
    free_streams: Vec<usize>,
    active_listeners: usize,
    active_streams: usize,
    udps: Vec<Option<UdpSocket>>,
    outbox: HashMap<usize, Vec<u8>>,
    ending: HashSet<usize>,
    read_buf: Vec<u8>,
    poll: Option<Poll>,
    events: Events,
    ready_listeners: VecDeque<usize>,
    ready_streams: VecDeque<usize>,
    listener_ready: Vec<bool>,
    stream_ready: Vec<bool>,
    io_work: u64,
}

impl Default for NetTables {
    fn default() -> Self {
        Self {
            listeners: Vec::new(),
            streams: Vec::new(),
            free_streams: Vec::new(),
            active_listeners: 0,
            active_streams: 0,
            udps: Vec::new(),
            outbox: HashMap::new(),
            ending: HashSet::new(),
            read_buf: Vec::new(),
            poll: None,
            events: Events::with_capacity(1024),
            ready_listeners: VecDeque::new(),
            ready_streams: VecDeque::new(),
            listener_ready: Vec::new(),
            stream_ready: Vec::new(),
            io_work: 0,
        }
    }
}

impl NetTables {
    fn poll(&mut self) -> Result<&mut Poll, std::io::Error> {
        if self.poll.is_none() {
            self.poll = Some(Poll::new()?);
        }
        Ok(self.poll.as_mut().expect("poll initialized"))
    }

    fn has_active(&self) -> bool {
        self.active_listeners > 0 || self.active_streams > 0
    }

    fn mark_stream_ready(&mut self, id: usize) {
        let active = self.streams.get(id).and_then(Option::as_ref).is_some();
        if !active {
            return;
        }
        if let Some(flag) = self.stream_ready.get_mut(id)
            && !*flag
        {
            *flag = true;
            self.ready_streams.push_back(id);
        }
    }

    fn next_ready_listener(&mut self) -> Option<usize> {
        while let Some(id) = self.ready_listeners.pop_front() {
            if let Some(flag) = self.listener_ready.get_mut(id) {
                *flag = false;
            }
            if self.listeners.get(id).and_then(Option::as_ref).is_some() {
                return Some(id);
            }
        }
        None
    }

    fn next_ready_stream(&mut self) -> Option<usize> {
        while let Some(id) = self.ready_streams.pop_front() {
            if let Some(flag) = self.stream_ready.get_mut(id) {
                *flag = false;
            }
            if self.streams.get(id).and_then(Option::as_ref).is_some() {
                return Some(id);
            }
        }
        None
    }

    fn poll_ready(&mut self, timeout_ms: u64) -> Result<(), std::io::Error> {
        if self.poll.is_none() {
            return Ok(());
        }
        // Sockets recolocados na fila precisam ser atendidos sem esperar um
        // novo evento de borda do `mio`.
        let timeout_ms = if self.ready_streams.is_empty() && self.ready_listeners.is_empty() {
            timeout_ms
        } else {
            0
        };
        let NetTables {
            poll,
            events,
            listeners,
            streams,
            ready_listeners,
            ready_streams,
            listener_ready,
            stream_ready,
            ..
        } = self;
        poll.as_mut()
            .expect("poll exists")
            .poll(events, Some(Duration::from_millis(timeout_ms)))?;
        for event in events.iter() {
            let token = event.token().0;
            if token == 0 {
                continue;
            }
            if token & STREAM_TOKEN_FLAG != 0 {
                let id = (token & !STREAM_TOKEN_FLAG) - 1;
                if streams.get(id).and_then(Option::as_ref).is_some() {
                    let mark = match stream_ready.get_mut(id) {
                        Some(flag) if !*flag => {
                            *flag = true;
                            true
                        }
                        _ => false,
                    };
                    if mark {
                        ready_streams.push_back(id);
                    }
                }
            } else {
                let id = token - 1;
                if listeners.get(id).and_then(Option::as_ref).is_some() {
                    let mark = match listener_ready.get_mut(id) {
                        Some(flag) if !*flag => {
                            *flag = true;
                            true
                        }
                        _ => false,
                    };
                    if mark {
                        ready_listeners.push_back(id);
                    }
                }
            }
        }
        Ok(())
    }
}

fn register_listener(
    tables: &mut NetTables,
    mut listener: TcpListener,
) -> Result<usize, std::io::Error> {
    let id = tables.listeners.len();
    let token = Token(id + 1);
    tables
        .poll()?
        .registry()
        .register(&mut listener, token, Interest::READABLE)?;
    tables.listeners.push(Some(listener));
    tables.listener_ready.push(false);
    tables.active_listeners += 1;
    Ok(id)
}

fn register_stream(tables: &mut NetTables, mut stream: TcpStream) -> Result<usize, std::io::Error> {
    let id = match tables.free_streams.pop() {
        Some(id) => id,
        None => {
            let id = tables.streams.len();
            tables.streams.push(None);
            tables.stream_ready.push(false);
            id
        }
    };
    let token = Token(STREAM_TOKEN_FLAG | (id + 1));
    tables
        .poll()?
        .registry()
        .register(&mut stream, token, Interest::READABLE)?;
    tables.streams[id] = Some(stream);
    tables.stream_ready[id] = false;
    tables.active_streams += 1;
    Ok(id)
}

fn bind_tcp_listener(host: &str, port: u16) -> Result<TcpListener, std::io::Error> {
    let mut last_error = None;
    for address in (host, port).to_socket_addrs()? {
        match TcpListener::bind(address) {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("TCP address resolved to no endpoints")))
}

fn accepted_stream(id: usize, wait: bool) -> Result<Option<usize>, std::io::Error> {
    NET.with(|n| {
        let mut tables = n.borrow_mut();
        loop {
            let accepted = tables
                .listeners
                .get(id)
                .and_then(Option::as_ref)
                .ok_or_else(|| std::io::Error::other("Invalid listener"))?
                .accept();
            match accepted {
                Ok((stream, _)) => {
                    let sid = register_stream(&mut tables, stream)?;
                    if !wait {
                        tables.mark_stream_ready(sid);
                    }
                    tables.io_work = tables.io_work.saturating_add(1);
                    return Ok(Some(sid));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && wait => {
                    let NetTables { poll, events, .. } = &mut *tables;
                    poll.as_mut()
                        .ok_or_else(|| std::io::Error::other("TCP poller is not initialized"))?
                        .poll(events, None)?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
                Err(error) => return Err(error),
            }
        }
    })
}

fn close_stream(tables: &mut NetTables, id: usize) {
    if let Some(slot) = tables.streams.get_mut(id)
        && slot.take().is_some()
    {
        tables.active_streams = tables.active_streams.saturating_sub(1);
        tables.free_streams.push(id);
    }
    if let Some(flag) = tables.stream_ready.get_mut(id) {
        *flag = false;
    }
    if let Some(pos) = tables.ready_streams.iter().position(|&ready| ready == id) {
        tables.ready_streams.remove(pos);
    }
    tables.outbox.remove(&id);
    tables.ending.remove(&id);
}

fn close_listener(tables: &mut NetTables, id: usize) {
    if let Some(slot) = tables.listeners.get_mut(id)
        && slot.take().is_some()
    {
        tables.active_listeners = tables.active_listeners.saturating_sub(1);
    }
    if let Some(flag) = tables.listener_ready.get_mut(id) {
        *flag = false;
    }
    if let Some(pos) = tables.ready_listeners.iter().position(|&ready| ready == id) {
        tables.ready_listeners.remove(pos);
    }
}

fn update_stream_interest(tables: &mut NetTables, id: usize) -> Result<(), std::io::Error> {
    let interest = if tables.outbox.get(&id).is_some_and(|buf| !buf.is_empty()) {
        Interest::READABLE | Interest::WRITABLE
    } else {
        Interest::READABLE
    };
    let NetTables { poll, streams, .. } = tables;
    let Some(stream) = streams.get_mut(id).and_then(Option::as_mut) else {
        return Ok(());
    };
    let Some(poll) = poll.as_mut() else {
        return Ok(());
    };
    let token = Token(STREAM_TOKEN_FLAG | (id + 1));
    poll.registry().reregister(stream, token, interest)
}

fn write_tcp_bytes(id: usize, bytes: &[u8]) -> Result<i32, String> {
    NET.with(|n| {
        let mut tables = n.borrow_mut();
        if tables
            .streams
            .get(id)
            .and_then(|stream| stream.as_ref())
            .is_none()
        {
            return Err("Invalid stream".to_string());
        }

        let mut written = 0usize;
        let has_pending = tables.outbox.get(&id).is_some_and(|buf| !buf.is_empty());
        if !has_pending {
            let mut error = None;
            {
                let stream = tables
                    .streams
                    .get_mut(id)
                    .and_then(|stream| stream.as_mut())
                    .expect("validated stream");
                while written < bytes.len() {
                    match stream.write(&bytes[written..]) {
                        Ok(0) => break,
                        Ok(count) => written += count,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(write_error) => {
                            error = Some(write_error);
                            break;
                        }
                    }
                }
            }
            if let Some(error) = error {
                close_stream(&mut tables, id);
                return Err(format!("write error: {error}"));
            }
            if written == bytes.len() {
                tables.outbox.remove(&id);
                return Ok(1);
            }
        }

        tables
            .outbox
            .entry(id)
            .or_default()
            .extend_from_slice(&bytes[written..]);
        match flush_stream(&mut tables, id) {
            Ok(true) => Ok(1),
            Ok(false) => Ok(0),
            Err(error) => {
                close_stream(&mut tables, id);
                Err(format!("write error: {error}"))
            }
        }
    })
}

/// Converte um array JS de bytes em um `Vec<u8>` (sem passar por texto hex).
fn array_to_bytes(host: &dyn BuiltinHost, value: Value) -> Result<Vec<u8>, HostError> {
    let len = atom_objects::array_length(host.heap(), value)
        .ok_or_else(|| HostError::Error("expected byte array".to_string()))?;
    let mut bytes = Vec::with_capacity(len as usize);
    for idx in 0..len {
        let byte = atom_objects::array_get(host.heap(), value, idx)
            .and_then(|item| item.as_f64().ok())
            .map(|number| number as i64 as u8)
            .unwrap_or(0);
        bytes.push(byte);
    }
    Ok(bytes)
}

/// Converte bytes em um array JS de inteiros 0..255.
fn bytes_to_array(host: &mut dyn BuiltinHost, bytes: &[u8]) -> Result<Value, HostError> {
    let arr = host.alloc_array(bytes.len())?;
    let guard = host.roots().pin(arr);
    for (idx, &byte) in bytes.iter().enumerate() {
        atom_objects::array_set(
            host.heap_mut(),
            arr,
            idx as u32,
            Value::from_i32(i32::from(byte)),
        )
        .map_err(HostError::from)?;
    }
    drop(guard);
    Ok(arr)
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
    update_stream_interest(tables, id)?;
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
    thread_local! {
        static CACHE: RefCell<(u64, String)> = const { RefCell::new((0, String::new())) };
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != secs || c.1.is_empty() {
            c.0 = secs;
            c.1 = http_date_from_secs(secs);
        }
        c.1.clone()
    })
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

struct HttpKeyCache {
    status: PropertyKey,
    message: PropertyKey,
    method: PropertyKey,
    url: PropertyKey,
    version: PropertyKey,
    headers: PropertyKey,
    body: PropertyKey,
    consumed: PropertyKey,
    header_names: RefCell<HashMap<String, PropertyKey>>,
}

impl HttpKeyCache {
    fn new() -> Self {
        Self {
            status: PropertyKey::from_utf8("status"),
            message: PropertyKey::from_utf8("message"),
            method: PropertyKey::from_utf8("method"),
            url: PropertyKey::from_utf8("url"),
            version: PropertyKey::from_utf8("version"),
            headers: PropertyKey::from_utf8("headers"),
            body: PropertyKey::from_utf8("body"),
            consumed: PropertyKey::from_utf8("consumed"),
            header_names: RefCell::new(HashMap::new()),
        }
    }

    fn header_name(&self, name: &str) -> PropertyKey {
        if let Some(key) = self.header_names.borrow().get(name) {
            return key.clone();
        }
        let key = PropertyKey::from_utf8(name);
        let mut cache = self.header_names.borrow_mut();
        if cache.len() < 64 {
            cache.insert(name.to_string(), key.clone());
        }
        key
    }
}

thread_local! {
    static HTTP_KEYS: HttpKeyCache = HttpKeyCache::new();
}

/// Tenta interpretar uma requisição HTTP/1.1 sem exigir o corpo completo.
/// Rejeita request smuggling (TE+CL ou múltiplos CL).
pub fn parse_http_incremental(raw: &str) -> HttpParseOutcome {
    parse_http_incremental_bytes(raw.as_bytes())
}

/// Variante do parser incremental que trabalha diretamente sobre bytes,
/// evitando converter todo o buffer recebido em `String`.
pub fn parse_http_incremental_bytes(raw: &[u8]) -> HttpParseOutcome {
    fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        if needle.is_empty() || haystack.len() < needle.len() {
            return None;
        }
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }
    fn strip_cr(line: &[u8]) -> &[u8] {
        line.strip_suffix(b"\r").unwrap_or(line)
    }

    let (head_end, sep_len) = if let Some(pos) = find_bytes(raw, b"\r\n\r\n") {
        (pos, 4usize)
    } else if let Some(pos) = find_bytes(raw, b"\n\n") {
        (pos, 2usize)
    } else {
        return HttpParseOutcome::Incomplete;
    };
    let head = &raw[..head_end];
    let body_start = head_end + sep_len;
    if head.is_empty() {
        return HttpParseOutcome::Error("400 Bad Request: missing request line".to_string());
    }
    let mut lines = head.split(|&byte| byte == b'\n');
    let req_line_raw = strip_cr(lines.next().unwrap_or_default());
    let req_line = String::from_utf8_lossy(req_line_raw);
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

    for line_raw in lines {
        let line = strip_cr(line_raw);
        let Some(colon) = line.iter().position(|&byte| byte == b':') else {
            return HttpParseOutcome::Error("400 Bad Request: malformed header".to_string());
        };
        let key_bytes = &line[..colon];
        let value_bytes = &line[colon + 1..];
        let key = String::from_utf8_lossy(key_bytes);
        if key.chars().any(char::is_whitespace) {
            return HttpParseOutcome::Error(
                "400 Bad Request: whitespace in header name".to_string(),
            );
        }
        let kl = key.to_ascii_lowercase();
        let vt = String::from_utf8_lossy(value_bytes).trim().to_string();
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
        body: String::from_utf8_lossy(body).into_owned(),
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

    ctx.register_global_fn("__atom_tcp_poll", 1, |host, _this, args| {
        let timeout_ms = args
            .first()
            .and_then(|value| host.to_number(*value).ok())
            .unwrap_or(0.0)
            .clamp(0.0, 50.0) as u64;
        NET.with(|n| -> Result<(), HostError> {
            let mut tables = n.borrow_mut();
            tables
                .poll_ready(timeout_ms)
                .map_err(|error| HostError::Error(format!("TCP readiness poll failed: {error}")))?;
            Ok(())
        })?;
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn(
        "__atom_tcp_next_ready_listener",
        0,
        |_host, _this, _args| {
            let id = NET.with(|n| n.borrow_mut().next_ready_listener());
            Ok(Value::from_i32(id.map_or(-1, |id| id as i32)))
        },
    )?;

    ctx.register_global_fn("__atom_tcp_next_ready_stream", 0, |_host, _this, _args| {
        let id = NET.with(|n| n.borrow_mut().next_ready_stream());
        Ok(Value::from_i32(id.map_or(-1, |id| id as i32)))
    })?;

    ctx.register_global_fn("__atom_tcp_ready_stream_count", 0, |_host, _this, _args| {
        let count = NET.with(|n| n.borrow().ready_streams.len());
        Ok(Value::from_f64(count as f64))
    })?;

    ctx.register_global_fn("__atom_tcp_requeue_stream", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(-1.0);
        if id >= 0.0 {
            NET.with(|n| n.borrow_mut().mark_stream_ready(id as usize));
        }
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_tcp_has_active", 0, |_host, _this, _args| {
        let active = NET.with(|n| n.borrow().has_active());
        Ok(Value::from_bool(active))
    })?;

    ctx.register_global_fn("__atom_tcp_take_io_work", 0, |_host, _this, _args| {
        let worked = NET.with(|n| {
            let mut tables = n.borrow_mut();
            let worked = tables.io_work > 0;
            tables.io_work = 0;
            worked
        });
        Ok(Value::from_bool(worked))
    })?;

    // TCP listen / accept / connect / read / write
    ctx.register_global_fn("__atom_tcp_listen", 2, |host, _this, args| {
        let addr_host = str_arg(host, args, 0)?;
        let port = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0) as u16;
        let listener = bind_tcp_listener(&addr_host, port)
            .map_err(|e| HostError::Error(format!("EADDRINUSE: {e}")))?;
        let local_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let v6_listener = if addr_host == "127.0.0.1" || addr_host == "localhost" {
            bind_tcp_listener("::1", local_port).ok()
        } else {
            None
        };
        let (id, v6_id) = NET.with(|n| -> Result<_, HostError> {
            let mut t = n.borrow_mut();
            let id = register_listener(&mut t, listener).map_err(|error| {
                HostError::Error(format!("TCP poll registration failed: {error}"))
            })?;
            let v6_id = if let Some(l6) = v6_listener {
                register_listener(&mut t, l6)
                    .map(|vid| vid as isize)
                    .map_err(|error| {
                        HostError::Error(format!("TCP poll registration failed: {error}"))
                    })?
            } else {
                -1
            };
            Ok((id, v6_id))
        })?;
        let json = format!("{{\"id\":{id},\"v6_id\":{v6_id},\"port\":{local_port}}}");
        host.intern_utf8(&json)
    })?;

    ctx.register_global_fn("__atom_tcp_try_accept_one", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(-1.0) as isize;
        if id < 0 {
            return Ok(Value::from_i32(-1));
        }
        match accepted_stream(id as usize, false) {
            Ok(Some(sid)) => Ok(Value::from_f64(sid as f64)),
            Ok(None) => Ok(Value::from_i32(-1)),
            Err(error) => Err(HostError::Error(format!("accept error: {error}"))),
        }
    })?;

    ctx.register_global_fn("__atom_tcp_accept_one", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let sid = accepted_stream(id, true)
            .map_err(|error| HostError::Error(format!("accept error: {error}")))?
            .ok_or_else(|| HostError::Error("Invalid listener".to_string()))?;
        Ok(Value::from_f64(sid as f64))
    })?;

    ctx.register_global_fn("__atom_tcp_close_listener", 1, |_host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        NET.with(|n| {
            close_listener(&mut n.borrow_mut(), id);
        });
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_tcp_connect", 2, |host, _this, args| {
        let addr_host = str_arg(host, args, 0)?;
        let port = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(80.0) as u16;
        let stream = StdTcpStream::connect((addr_host.as_str(), port))
            .map_err(|e| HostError::Error(format!("ECONNREFUSED: {e}")))?;
        stream
            .set_nonblocking(true)
            .map_err(|e| HostError::Error(format!("socket setup failed: {e}")))?;
        let stream = TcpStream::from_std(stream);
        let sid = NET.with(|n| -> Result<_, HostError> {
            let mut t = n.borrow_mut();
            register_stream(&mut t, stream)
                .map_err(|error| HostError::Error(format!("TCP poll registration failed: {error}")))
        })?;
        Ok(Value::from_f64(sid as f64))
    })?;

    ctx.register_global_fn("__atom_tcp_connect_nonblocking", 2, |host, _this, args| {
        let addr_host = str_arg(host, args, 0)?;
        let port = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(80.0) as u16;
        let stream = StdTcpStream::connect((addr_host.as_str(), port))
            .map_err(|e| HostError::Error(format!("ECONNREFUSED: {e}")))?;
        stream
            .set_nonblocking(true)
            .map_err(|e| HostError::Error(format!("socket setup failed: {e}")))?;
        let stream = TcpStream::from_std(stream);
        let sid = NET.with(|n| -> Result<_, HostError> {
            let mut t = n.borrow_mut();
            register_stream(&mut t, stream)
                .map_err(|error| HostError::Error(format!("TCP poll registration failed: {error}")))
        })?;
        Ok(Value::from_f64(sid as f64))
    })?;

    ctx.register_global_fn("__atom_tcp_write", 2, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let text = str_arg(host, args, 1)?;
        let status = write_tcp_bytes(id, text.as_bytes()).map_err(HostError::Error)?;
        Ok(Value::from_i32(status))
    })?;

    ctx.register_global_fn("__atom_tcp_write_utf8", 2, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let text = str_arg(host, args, 1)?;
        let status = write_tcp_bytes(id, text.as_bytes()).map_err(HostError::Error)?;
        Ok(Value::from_i32(status))
    })?;

    ctx.register_global_fn("__atom_tcp_write_bytes", 2, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        let value = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        let status = if let Some(bytes) = crate::native_buffer::native_buffer_bytes(host, value) {
            write_tcp_bytes(id, bytes)
        } else {
            let bytes = array_to_bytes(host, value)?;
            write_tcp_bytes(id, &bytes)
        }
        .map_err(HostError::Error)?;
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
                            if n > 0 {
                                t.io_work = t.io_work.saturating_add(1);
                            }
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

    ctx.register_global_fn("__atom_tcp_try_read_bytes", 1, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        const MAX: usize = 65536;
        let outcome: Result<Option<Vec<u8>>, String> = NET.with(|n| {
            let mut tables = n.borrow_mut();
            if tables
                .streams
                .get(id)
                .and_then(|stream| stream.as_ref())
                .is_none()
            {
                return Ok(Some(Vec::new()));
            }
            let mut buf = std::mem::take(&mut tables.read_buf);
            if buf.len() < MAX {
                buf.resize(MAX, 0);
            }
            let read = {
                let stream = tables
                    .streams
                    .get_mut(id)
                    .and_then(|stream| stream.as_mut())
                    .expect("validated stream");
                loop {
                    match stream.read(&mut buf[..MAX]) {
                        Ok(0) => break Ok(Some(Vec::new())),
                        Ok(count) => {
                            if count > 0 {
                                tables.io_work = tables.io_work.saturating_add(1);
                            }
                            break Ok(Some(buf[..count].to_vec()));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            break Ok(None);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(error) => break Err(format!("read error: {error}")),
                    }
                }
            };
            tables.read_buf = buf;
            read
        });
        match outcome {
            Ok(Some(bytes)) => {
                if bytes.is_empty() {
                    host.intern_utf8("")
                } else {
                    bytes_to_array(host, &bytes)
                }
            }
            Ok(None) => Ok(Value::NULL),
            Err(error) => Err(HostError::Error(error)),
        }
    })?;

    ctx.register_global_fn("__atom_tcp_try_read_buf", 1, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        const MAX: usize = 65536;
        let outcome: Result<Option<Vec<u8>>, String> = NET.with(|n| {
            let mut tables = n.borrow_mut();
            if tables
                .streams
                .get(id)
                .and_then(|stream| stream.as_ref())
                .is_none()
            {
                return Ok(Some(Vec::new()));
            }
            let mut buf = std::mem::take(&mut tables.read_buf);
            if buf.len() < MAX {
                buf.resize(MAX, 0);
            }
            let read = {
                let stream = tables
                    .streams
                    .get_mut(id)
                    .and_then(|stream| stream.as_mut())
                    .expect("validated stream");
                loop {
                    match stream.read(&mut buf[..MAX]) {
                        Ok(0) => break Ok(Some(Vec::new())),
                        Ok(count) => {
                            if count > 0 {
                                tables.io_work = tables.io_work.saturating_add(1);
                            }
                            break Ok(Some(buf[..count].to_vec()));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            break Ok(None);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(error) => break Err(format!("read error: {error}")),
                    }
                }
            };
            tables.read_buf = buf;
            read
        });
        match outcome {
            Ok(Some(bytes)) => {
                if bytes.is_empty() {
                    host.intern_utf8("")
                } else {
                    crate::native_buffer::alloc_native_buffer(host, bytes)
                }
            }
            Ok(None) => Ok(Value::NULL),
            Err(error) => Err(HostError::Error(error)),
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

    ctx.register_global_fn("__atom_tcp_read_bytes", 1, |host, _this, args| {
        let id = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
        const MAX: usize = 8192;
        let outcome: Result<Vec<u8>, String> = NET.with(|n| {
            let mut tables = n.borrow_mut();
            if tables
                .streams
                .get(id)
                .and_then(|stream| stream.as_ref())
                .is_none()
            {
                return Err("Invalid stream".to_string());
            }
            let mut buf = std::mem::take(&mut tables.read_buf);
            if buf.len() < MAX {
                buf.resize(MAX, 0);
            }
            let result = {
                let stream = tables
                    .streams
                    .get_mut(id)
                    .and_then(|stream| stream.as_mut())
                    .expect("validated stream");
                stream
                    .read(&mut buf[..MAX])
                    .map(|count| buf[..count].to_vec())
            };
            tables.read_buf = buf;
            result.map_err(|error| format!("read error: {error}"))
        });
        let bytes = outcome.map_err(HostError::Error)?;
        if bytes.is_empty() {
            host.intern_utf8("")
        } else {
            bytes_to_array(host, &bytes)
        }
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

    ctx.register_global_fn("__atom_http_try_parse_buf", 1, |host, _this, args| {
        let buf_val = args.first().copied().unwrap_or(Value::UNDEFINED);
        let outcome = match crate::native_buffer::native_buffer_bytes(host, buf_val) {
            Some(bytes) => parse_http_incremental_bytes(bytes),
            None => parse_http_incremental_bytes(&[]),
        };
        let obj_proto = host.intrinsics().object_proto;
        let out = host.alloc_object(obj_proto)?;
        let out_g = host.roots().pin(out);
        let (
            status_key,
            message_key,
            method_key,
            url_key,
            version_key,
            headers_key,
            body_key,
            consumed_key,
        ) = HTTP_KEYS.with(|keys| {
            (
                keys.status.clone(),
                keys.message.clone(),
                keys.method.clone(),
                keys.url.clone(),
                keys.version.clone(),
                keys.headers.clone(),
                keys.body.clone(),
                keys.consumed.clone(),
            )
        });
        match outcome {
            HttpParseOutcome::Incomplete => {
                let s = host.intern_utf8("incomplete")?;
                host.set_property(out, &status_key, s)?;
            }
            HttpParseOutcome::Error(message) => {
                let s = host.intern_utf8("error")?;
                host.set_property(out, &status_key, s)?;
                let m = host.intern_utf8(&message)?;
                host.set_property(out, &message_key, m)?;
            }
            HttpParseOutcome::Complete {
                method,
                path,
                version,
                headers,
                body,
                consumed,
            } => {
                let s = host.intern_utf8("complete")?;
                host.set_property(out, &status_key, s)?;
                let m = host.intern_utf8(&method)?;
                host.set_property(out, &method_key, m)?;
                let p = host.intern_utf8(&path)?;
                host.set_property(out, &url_key, p)?;
                let v = host.intern_utf8(&version)?;
                host.set_property(out, &version_key, v)?;
                let hdrs_obj = host.alloc_object(obj_proto)?;
                let hg = host.roots().pin(hdrs_obj);
                for (k, val) in headers {
                    let v_str = host.intern_utf8(&val)?;
                    let key = HTTP_KEYS.with(|keys| keys.header_name(&k));
                    host.set_property(hdrs_obj, &key, v_str)?;
                }
                host.set_property(out, &headers_key, hdrs_obj)?;
                drop(hg);
                let b = host.intern_utf8(&body)?;
                host.set_property(out, &body_key, b)?;
                host.set_property(out, &consumed_key, Value::from_f64(consumed as f64))?;
            }
        }
        drop(out_g);
        Ok(out)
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
        globalThis.__atom_active_servers = globalThis.__atom_active_servers || [];
        globalThis.__atom_active_sockets = globalThis.__atom_active_sockets || [];
        globalThis.__atom_listener_registry = globalThis.__atom_listener_registry || [];

        // ND-10: net
        const MAX_READS_PER_PUMP = 8;
        function socketBytes(data) {
            return Buffer.isBuffer(data) ? data : Buffer.from(String(data), "utf8");
        }
        class NetSocket extends EventEmitter {
            constructor(id, blocking) {
                super();
                this._id = id;
                this._blocking = !!blocking;
                this._closed = false;
                this._ending = false;
                this._needsFlush = false;
                this._paused = false;
                this._writeCallbacks = [];
                this.destroyed = false;
                this.readable = true;
                this.writable = true;
                this._dataHandler = null;
                this._eofHandler = null;
                if (id >= 0) globalThis.__atom_active_sockets[id] = this;
            }
            write(data, encoding, callback) {
                if (typeof encoding === "function") callback = encoding;
                if (this._closed) {
                    if (typeof callback === "function") callback(new Error("Socket is closed"));
                    return false;
                }
                try {
                    let status;
                    if (typeof data === "string") {
                        status = __atom_tcp_write_utf8(this._id, data);
                    } else {
                        const bytes = socketBytes(data);
                        status = __atom_tcp_write_bytes(this._id, bytes);
                    }
                    this._needsFlush = status === 0;
                    if (typeof callback === "function") {
                        if (this._needsFlush) this._writeCallbacks.push(callback);
                        else callback();
                    }
                    return true;
                } catch (e) {
                    this._forceClose();
                    if (typeof callback === "function") callback(e);
                    return false;
                }
            }
            readOnce() {
                const txt = __atom_tcp_read(this._id);
                if (txt.length > 0) this.emit("data", Buffer.from(txt, "utf8"));
                return txt;
            }
            _pump() {
                let reads = 0;
                while (!this._closed && !this._paused) {
                    if (reads >= MAX_READS_PER_PUMP) {
                        __atom_tcp_requeue_stream(this._id);
                        break;
                    }
                    let chunk;
                    try { chunk = __atom_tcp_try_read_buf(this._id); }
                    catch (e) { this._forceClose(); return; }
                    if (chunk === null) break;
                    reads++;
                    if (chunk === "") {
                        this.readable = false;
                        try { this.emit("end"); }
                        catch (e) {
                            console.error("Atom socket end listener failed:", e && e.stack ? e.stack : e);
                            this._forceClose();
                            return;
                        }
                        this._forceClose();
                        return;
                    }
                    if (this._dataHandler) {
                        try { this._dataHandler(chunk); }
                        catch (e) {
                            console.error("Atom socket data handler failed:", e && e.stack ? e.stack : e);
                            this._forceClose();
                            return;
                        }
                    } else {
                        try { this.emit("data", chunk); }
                        catch (e) {
                            console.error("Atom socket data listener failed:", e && e.stack ? e.stack : e);
                            this._forceClose();
                            return;
                        }
                    }
                }
                if (!this._closed && (this._needsFlush || this._ending)) {
                    try { this._flush(); }
                    catch (e) {
                        console.error("Atom socket write callback failed:", e && e.stack ? e.stack : e);
                        this._forceClose();
                    }
                }
            }
            _flush() {
                if (this._closed || (!this._needsFlush && !this._ending)) return;
                let status;
                try { status = __atom_tcp_try_flush(this._id); }
                catch (e) { this._forceClose(); return; }
                if (status === 1) {
                    this._needsFlush = false;
                    const callbacks = this._writeCallbacks.splice(0);
                    for (const callback of callbacks) callback();
                    if (this._ending) this._finishClose();
                } else if (status < 0) {
                    this._forceClose();
                }
            }
            _pumpBlockingOnce() {
                if (this._closed) return;
                let data;
                try { data = __atom_tcp_read_bytes(this._id); }
                catch (e) { this._forceClose(); return; }
                if (!data || data.length === 0) { this._forceClose(); return; }
                const chunk = new Buffer(data);
                if (this._dataHandler) {
                    try { this._dataHandler(chunk); }
                    catch (e) { this._forceClose(); }
                } else this.emit("data", chunk);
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
                this.destroyed = true;
                this.writable = false;
                this.readable = false;
                __atom_tcp_close(this._id);
                globalThis.__atom_active_sockets[this._id] = undefined;
                if (this._ending) this.emit("finish");
                if (this._events && this._events.close) this.emit("close");
                this._notifyClose();
            }
            _forceClose() {
                if (this._closed) return;
                this._closed = true;
                this.destroyed = true;
                this.writable = false;
                this.readable = false;
                __atom_tcp_close(this._id);
                globalThis.__atom_active_sockets[this._id] = undefined;
                for (const callback of this._writeCallbacks.splice(0)) {
                    callback(new Error("Socket closed before write completed"));
                }
                if (this._events && this._events.close) this.emit("close");
                this._notifyClose();
            }
            end(data, encoding, callback) {
                if (typeof data === "function") { callback = data; data = undefined; }
                else if (typeof encoding === "function") callback = encoding;
                if (typeof callback === "function") this.once("finish", callback);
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
            destroy(error) {
                if (error) this.emit("error", error);
                this._forceClose();
                return this;
            }
            pause() { this._paused = true; return this; }
            resume() { this._paused = false; return this; }
            setTimeout() { return this; }
            setNoDelay() { return this; }
            setKeepAlive() { return this; }
            cork() {}
            uncork() {}
            ref() { return this; }
            unref() { return this; }
        }
        globalThis.__atom_poll_io = (timeoutMs = 0, forEventLoop = false) => {
            __atom_tcp_poll(timeoutMs);
            const listeners = globalThis.__atom_listener_registry;
            let lid;
            while ((lid = __atom_tcp_next_ready_listener()) >= 0) {
                const server = listeners[lid];
                if (server) {
                    try { server._pollAccepts(lid); }
                    catch (e) { console.error("Atom server accept callback failed:", e); }
                }
            }
            const socks = globalThis.__atom_active_sockets;
            let streamTurns = __atom_tcp_ready_stream_count();
            let sid;
            while (streamTurns-- > 0 && (sid = __atom_tcp_next_ready_stream()) >= 0) {
                const sock = socks[sid];
                if (sock && !sock._closed) {
                    try { sock._pump(); }
                    catch (e) {
                        console.error("Atom socket I/O callback failed:", e && e.stack ? e.stack : e);
                        sock._forceClose();
                    }
                }
            }
            const active = __atom_tcp_has_active();
            const worked = __atom_tcp_take_io_work();
            if (forEventLoop) return (active ? 1 : 0) | (worked ? 2 : 0);
            return active;
        };
        globalThis.__atom_poll_servers = () => { globalThis.__atom_poll_io(); };
        globalThis.__atom_close_all_servers = () => {
            for (const s of globalThis.__atom_active_servers.splice(0)) {
                try { s.close(); } catch (e) {}
            }
            const socks = globalThis.__atom_active_sockets;
            for (const sock of socks) {
                if (sock) {
                    try { sock._forceClose(); } catch (e) {}
                }
            }
            socks.length = 0;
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
                globalThis.__atom_listener_registry[this._id] = this;
                if (this._v6_id >= 0) globalThis.__atom_listener_registry[this._v6_id] = this;
                const server = this;
                const notify = () => {
                    server.emit("listening");
                    if (typeof cb === "function") cb.call(server);
                };
                if (typeof process !== "undefined" && typeof process.nextTick === "function") process.nextTick(notify);
                else if (typeof queueMicrotask === "function") queueMicrotask(notify);
                else notify();
                return this;
            }
            _pollAccepts(lid) {
                if (lid < 0) return;
                while (true) {
                    let sid;
                    try { sid = __atom_tcp_try_accept_one(lid); }
                    catch (e) { return; }
                    if (sid < 0) break;
                    const sock = new NetSocket(sid, false);
                    this.emit("connection", sock);
                }
            }
            address() { return { port: this._port, family: "IPv4", address: "127.0.0.1" }; }
            setTimeout(msecs = 0, callback) {
                const timeout = Number(msecs);
                if (!Number.isFinite(timeout) || timeout < 0) {
                    throw new RangeError("timeout must be a non-negative finite number");
                }
                if (timeout !== 0) {
                    throw new Error("Nonzero HTTP server timeouts are not supported");
                }
                this.timeout = timeout;
                if (typeof callback === "function") this.on("timeout", callback);
                return this;
            }
            acceptOne() {
                const sid = __atom_tcp_accept_one(this._id);
                const sock = new NetSocket(sid, true);
                this.emit("connection", sock);
                return sock;
            }
            close(cb) {
                const idx = globalThis.__atom_active_servers.indexOf(this);
                if (idx >= 0) globalThis.__atom_active_servers.splice(idx, 1);
                if (this._id >= 0) {
                    __atom_tcp_close_listener(this._id);
                    globalThis.__atom_listener_registry[this._id] = undefined;
                }
                if (this._v6_id >= 0) {
                    __atom_tcp_close_listener(this._v6_id);
                    globalThis.__atom_listener_registry[this._v6_id] = undefined;
                }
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
        const tlsUnavailable = () => {
            throw new Error("TLS is not supported by this runtime");
        };
        class TLSSocket {
            constructor() { tlsUnavailable(); }
        }
        globalThis.__nodeModules.tls = {
            createServer: tlsUnavailable,
            connect: tlsUnavailable,
            createSecureContext: tlsUnavailable,
            TLSSocket,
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
                this._bodyScheduled = false;
                this._bodyEmitted = false;
            }
            _scheduleBody() {
                if (!this._bodyScheduled) {
                    this._bodyScheduled = true;
                    Promise.resolve().then(() => {
                        if (this._bodyEmitted) return;
                        this._bodyEmitted = true;
                        if (this.body) this.emit("data", Buffer.from(this.body, "utf8"));
                        this.emit("end");
                    });
                }
            }
            on(event, listener) {
                EventEmitter.prototype.on.call(this, event, listener);
                if (event === "data" || event === "end") this._scheduleBody();
                return this;
            }
            resume() {
                this._scheduleBody();
                return this;
            }
            pause() { return this; }
            pipe(dest) {
                this.on("data", (chunk) => dest.write(chunk));
                this.on("end", () => dest.end());
                return dest;
            }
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
        const EMPTY_HTTP_BUFFER = Buffer.alloc(0);
        const httpMod = {
            METHODS: ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"],
            STATUS_CODES: { 200: "OK", 201: "Created", 400: "Bad Request", 404: "Not Found", 500: "Internal Server Error" },
            parseRequestStrict: (raw) => JSON.parse(__atom_http_parse_strict(String(raw))),
            createServer: (options, handler) => {
                if (typeof options === "function") handler = options;
                const srv = new NetServer();
                if (typeof handler === "function") srv.on("request", handler);
                srv.on("connection", (sock) => {
                    const conn = {
                        buffer: EMPTY_HTTP_BUFFER,
                        closed: false,
                        onData(chunk) {
                            if (this.closed) return;
                            const bytes = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), "utf8");
                            if (!this.buffer || this.buffer.length === 0) this.buffer = bytes;
                            else this.buffer = Buffer.concat([this.buffer, bytes]);
                            this.process();
                        },
                        onClose() {
                            this.closed = true;
                            this.buffer = EMPTY_HTTP_BUFFER;
                        },
                        process() {
                            while (!this.closed && this.buffer && this.buffer.length > 0) {
                                const outcome = __atom_http_try_parse_buf(this.buffer);
                                if (outcome.status === "incomplete") return;
                                if (outcome.status === "error") {
                                    this.closed = true;
                                    try { sock.end("HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\ndate: " + __atom_http_date() + "\r\nconnection: close\r\n\r\n"); } catch (e) {}
                                    return;
                                }
                                if (outcome.consumed >= this.buffer.length) this.buffer = EMPTY_HTTP_BUFFER;
                                else this.buffer = this.buffer.slice(outcome.consumed);
                                const connHeader = outcome.headers && outcome.headers.connection ? String(outcome.headers.connection).toLowerCase() : "";
                                const upgradeHeader = outcome.headers && outcome.headers.upgrade ? String(outcome.headers.upgrade).toLowerCase() : "";
                                if (connHeader.split(",").some((token) => token.trim() === "upgrade") && upgradeHeader) {
                                    const req = new IncomingMessage(outcome, sock);
                                    const head = this.buffer;
                                    this.buffer = EMPTY_HTTP_BUFFER;
                                    this.closed = true;
                                    sock._dataHandler = null;
                                    if (!srv.emit("upgrade", req, sock, head)) {
                                        sock.end("HTTP/1.1 426 Upgrade Required\r\nconnection: close\r\ncontent-length: 0\r\n\r\n");
                                    }
                                    return;
                                }
                                const keepAlive = outcome.version === "HTTP/1.1" ? !connHeader.includes("close") : connHeader.includes("keep-alive");
                                const req = new IncomingMessage(outcome, sock);
                                const res = new ServerResponse(sock, keepAlive);
                                req.res = res;
                                res.req = req;
                                try {
                                    if (!srv.emit("request", req, res)) {
                                        res.statusCode = 404;
                                        res.end();
                                    }
                                } catch (e) {
                                    console.error("Atom HTTP request handler failed:", e && e.stack ? e.stack : e);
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
        globalThis.__nodeModules.https = {
            createServer: tlsUnavailable,
            request: tlsUnavailable,
            get: tlsUnavailable,
        };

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
        const http2Unavailable = () => {
            throw new Error("HTTP/2 is not supported by this runtime");
        };
        globalThis.__nodeModules.http2 = {
            createServer: http2Unavailable,
            createSecureServer: http2Unavailable,
            connect: http2Unavailable,
            constants: { HTTP2_HEADER_PATH: ":path", HTTP2_HEADER_METHOD: ":method", HTTP2_HEADER_STATUS: ":status" },
        };
        class WebSocket extends EventEmitter {
            constructor(address, protocols) {
                super();
                const target = new URL(String(address));
                if (target.protocol !== "ws:") {
                    throw new TypeError("Only ws:// is supported until TLS transport is available");
                }
                this.url = String(address);
                this.protocol = "";
                this.extensions = "";
                this.readyState = WebSocket.CONNECTING;
                this.bufferedAmount = 0;
                this.binaryType = "nodebuffer";
                this._target = target;
                this._buffer = Buffer.alloc(0);
                this._fragmentOpcode = 0;
                this._fragments = [];
                this._fragmentLength = 0;
                this._closeSent = false;
                this._closeReceived = false;
                this._protocols = protocols === undefined ? [] :
                    (Array.isArray(protocols) ? protocols.map(String) : [String(protocols)]);
                const crypto = globalThis.__nodeModules.crypto;
                this._key = crypto.randomBytes(16).toString("base64");
                const port = Number(target.port) || 80;
                const host = target.hostname;
                const socketId = __atom_tcp_connect_nonblocking(host, port);
                this._socket = new NetSocket(socketId, false);
                this._socket.on("data", (chunk) => this._consume(chunk));
                this._socket.on("close", () => this._finishClose());
                const resource = target.pathname + target.search;
                const request =
                    "GET " + (resource || "/") + " HTTP/1.1\r\n" +
                    "Host: " + target.host + "\r\n" +
                    "Upgrade: websocket\r\n" +
                    "Connection: Upgrade\r\n" +
                    "Sec-WebSocket-Key: " + this._key + "\r\n" +
                    "Sec-WebSocket-Version: 13\r\n" +
                    (this._protocols.length ? "Sec-WebSocket-Protocol: " + this._protocols.join(", ") + "\r\n" : "") +
                    "\r\n";
                this._socket.write(request);
            }
            _consume(chunk) {
                this._buffer = Buffer.concat([this._buffer, chunk]);
                if (this.readyState === WebSocket.CONNECTING) {
                    const responseText = this._buffer.toString("utf8");
                    const end = responseText.indexOf("\r\n\r\n");
                    if (end < 0) {
                        if (this._buffer.length > 65536) this._fail("WebSocket handshake headers exceed limit");
                        return;
                    }
                    const headerEnd = end + 4;
                    const lines = responseText.slice(0, end).split("\r\n");
                    const status = lines.shift() || "";
                    const headers = Object.create(null);
                    for (const line of lines) {
                        const colon = line.indexOf(":");
                        if (colon <= 0) { this._fail("Invalid WebSocket handshake response"); return; }
                        const name = line.slice(0, colon).trim().toLowerCase();
                        const value = line.slice(colon + 1).trim();
                        headers[name] = headers[name] ? headers[name] + ", " + value : value;
                    }
                    const expected = globalThis.__nodeModules.crypto
                        .createHash("sha1")
                        .update(this._key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
                        .digest("base64");
                    if (!/^HTTP\/1\.[01] 101(?: |$)/.test(status) ||
                        (headers.upgrade || "").toLowerCase() !== "websocket" ||
                        !(headers.connection || "").toLowerCase().split(",").some((v) => v.trim() === "upgrade") ||
                        headers["sec-websocket-accept"] !== expected) {
                        this._fail("WebSocket handshake rejected");
                        return;
                    }
                    this.protocol = headers["sec-websocket-protocol"] || "";
                    if (this.protocol && !this._protocols.includes(this.protocol)) {
                        this._fail("Server selected an unrequested WebSocket subprotocol");
                        return;
                    }
                    this._buffer = this._buffer.slice(headerEnd);
                    this.readyState = WebSocket.OPEN;
                    this.emit("open");
                    if (typeof this.onopen === "function") this.onopen({ target: this });
                }
                if (this.readyState === WebSocket.OPEN || this.readyState === WebSocket.CLOSING) {
                    this._parseFrames();
                }
            }
            _parseFrames() {
                while (this._buffer.length >= 2) {
                    const first = this._buffer[0];
                    const second = this._buffer[1];
                    const fin = (first & 0x80) !== 0;
                    const opcode = first & 0x0f;
                    if ((first & 0x70) !== 0 || (second & 0x80) !== 0) {
                        this._fail("Invalid WebSocket frame flags");
                        return;
                    }
                    let length = second & 0x7f;
                    let offset = 2;
                    if (length === 126) {
                        if (this._buffer.length < 4) return;
                        length = this._buffer[2] * 256 + this._buffer[3];
                        offset = 4;
                    } else if (length === 127) {
                        if (this._buffer.length < 10) return;
                        length = 0;
                        for (let i = 2; i < 10; i++) {
                            if (length > 0x1fffff) { this._fail("WebSocket frame too large"); return; }
                            length = length * 256 + this._buffer[i];
                        }
                        offset = 10;
                    }
                    const control = opcode >= 8;
                    if (length > 16 * 1024 * 1024 ||
                        (control && (!fin || length > 125)) ||
                        (opcode !== 0 && opcode !== 1 && opcode !== 2 && opcode !== 8 && opcode !== 9 && opcode !== 10)) {
                        this._fail("Invalid or oversized WebSocket frame");
                        return;
                    }
                    if (this._buffer.length < offset + length) return;
                    const payload = this._buffer.slice(offset, offset + length);
                    this._buffer = this._buffer.slice(offset + length);
                    if (opcode === 9) {
                        this._sendFrame(10, payload);
                        this.emit("ping", payload);
                        continue;
                    }
                    if (opcode === 10) {
                        this.emit("pong", payload);
                        continue;
                    }
                    if (opcode === 8) {
                        this._closeReceived = true;
                        let code = 1005;
                        let reason = "";
                        if (payload.length === 1) { this._fail("Invalid WebSocket close frame"); return; }
                        if (payload.length >= 2) {
                            code = payload[0] * 256 + payload[1];
                            reason = payload.slice(2).toString("utf8");
                        }
                        this._closeCode = code;
                        this._closeReason = reason;
                        if (!this._closeSent) this._sendClose(payload);
                        this._socket.end();
                        this.readyState = WebSocket.CLOSING;
                        continue;
                    }
                    if (opcode === 0) {
                        if (this._fragmentOpcode === 0) { this._fail("Unexpected WebSocket continuation frame"); return; }
                        this._fragments.push(payload);
                        this._fragmentLength += payload.length;
                        if (this._fragmentLength > 16 * 1024 * 1024) { this._fail("WebSocket message too large"); return; }
                        if (fin) {
                            const complete = Buffer.concat(this._fragments, this._fragmentLength);
                            const originalOpcode = this._fragmentOpcode;
                            this._fragmentOpcode = 0;
                            this._fragments = [];
                            this._fragmentLength = 0;
                            this._deliver(originalOpcode, complete);
                        }
                        continue;
                    }
                    if (this._fragmentOpcode !== 0) { this._fail("Interleaved WebSocket data messages"); return; }
                    if (fin) this._deliver(opcode, payload);
                    else {
                        this._fragmentOpcode = opcode;
                        this._fragments = [payload];
                        this._fragmentLength = payload.length;
                    }
                }
            }
            _deliver(opcode, payload) {
                const isBinary = opcode === 2;
                const data = isBinary ? payload : payload.toString("utf8");
                this.emit("message", data, isBinary);
                if (typeof this.onmessage === "function") this.onmessage({ data, target: this });
            }
            _sendFrame(opcode, payload, fin) {
                if (this.readyState !== WebSocket.OPEN && !(opcode === 8 && this.readyState === WebSocket.CLOSING)) return;
                const length = payload.length;
                const mask = globalThis.__nodeModules.crypto.randomBytes(4);
                const header = [];
                header.push((fin === false ? 0 : 0x80) | opcode);
                if (length < 126) header.push(0x80 | length);
                else if (length <= 65535) header.push(0x80 | 126, (length >>> 8) & 0xff, length & 0xff);
                else {
                    header.push(0x80 | 127, 0, 0, 0, 0,
                        Math.floor(length / 0x1000000) & 0xff,
                        (length >>> 16) & 0xff,
                        (length >>> 8) & 0xff,
                        length & 0xff);
                }
                const masked = [];
                for (let i = 0; i < length; i++) masked.push(payload[i] ^ mask[i & 3]);
                this._socket.write(Buffer.concat([Buffer.from(header), mask, Buffer.from(masked)]));
            }
            _sendClose(payload) {
                if (this._closeSent) return;
                this._closeSent = true;
                this.readyState = WebSocket.CLOSING;
                this._sendFrame(8, payload);
            }
            _fail(message) {
                const error = new Error(message);
                this.emit("error", error);
                if (typeof this.onerror === "function") this.onerror({ error, message, target: this });
                this.readyState = WebSocket.CLOSING;
                if (this._socket) this._socket.destroy();
            }
            send(data) {
                if (this.readyState !== WebSocket.OPEN) throw new Error("WebSocket is not open");
                const binary = Buffer.isBuffer(data) || data instanceof Uint8Array;
                const payload = binary ? Buffer.from(data) : Buffer.from(String(data), "utf8");
                this._sendFrame(binary ? 2 : 1, payload);
            }
            ping(data) {
                if (this.readyState !== WebSocket.OPEN) throw new Error("WebSocket is not open");
                const payload = Buffer.isBuffer(data) ? data : Buffer.from(String(data), "utf8");
                if (payload.length > 125) throw new RangeError("WebSocket control payload exceeds 125 bytes");
                this._sendFrame(9, payload);
            }
            close(code, reason) {
                if (this.readyState === WebSocket.CLOSED || this.readyState === WebSocket.CLOSING) return;
                let payload = Buffer.alloc(0);
                if (code !== undefined) {
                    const message = reason === undefined ? "" : String(reason);
                    payload = Buffer.from([((code >>> 8) & 0xff), code & 0xff]);
                    payload = Buffer.concat([payload, Buffer.from(message, "utf8")]);
                    if (payload.length > 125) throw new RangeError("WebSocket close reason exceeds 123 bytes");
                }
                this._sendClose(payload);
                if (this._closeReceived) this._socket.end();
            }
            terminate() { if (this._socket) this._socket.destroy(); }
            _finishClose() {
                if (this.readyState === WebSocket.CLOSED) return;
                this.readyState = WebSocket.CLOSED;
                this.emit("close", this._closeCode || 1006, this._closeReason || "");
                if (typeof this.onclose === "function") {
                    this.onclose({ code: this._closeCode || 1006, reason: this._closeReason || "", wasClean: this._closeReceived, target: this });
                }
            }
            addEventListener(type, listener) { this.on(type, listener); }
            removeEventListener(type, listener) { this.off(type, listener); }
        }
        WebSocket.CONNECTING = 0;
        WebSocket.OPEN = 1;
        WebSocket.CLOSING = 2;
        WebSocket.CLOSED = 3;
        globalThis.WebSocket = WebSocket;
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
