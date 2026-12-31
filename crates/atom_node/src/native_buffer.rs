use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{
    BuiltinHost, BuiltinPayload, HeapCell, HostError, IndexedWrite, JsHeap, PropertyDescriptor,
    PropertyKey,
};
use atom_value::{CellId, Value};
use atom_vm::{VmContext, VmError};

/// Visão de `Buffer` sobre um `ArrayBuffer`: referência, deslocamento e tamanho.
///
/// Várias visões podem apontar para o mesmo bloco de bytes; escrever em uma
/// altera as outras, como no Node.
#[derive(Debug)]
pub struct NativeBufferData {
    pub buffer: CellId,
    pub offset: usize,
    pub length: usize,
}

impl BuiltinPayload for NativeBufferData {
    fn trace(&self, tracer: &mut Tracer) {
        tracer.mark(self.buffer);
    }

    fn supports_indexed(&self) -> bool {
        true
    }

    fn indexed_get(&self, heap: &JsHeap, index: u32) -> Option<Result<Value, HostError>> {
        let idx = index as usize;
        if idx >= self.length {
            return Some(Ok(Value::UNDEFINED));
        }
        let slice = atom_builtins::std09_buffers::array_buffer_range(
            heap,
            self.buffer,
            self.offset + idx,
            1,
        );
        Some(Ok(match slice {
            Some(bytes) => Value::from_i32(i32::from(bytes[0])),
            None => Value::UNDEFINED,
        }))
    }

    fn indexed_write(&self, index: u32, value: f64) -> Option<Result<IndexedWrite, HostError>> {
        let idx = index as usize;
        if idx >= self.length {
            return Some(Ok(IndexedWrite {
                buffer: self.buffer,
                offset: 0,
                len: 0,
                bytes: [0; 8],
            }));
        }
        let byte = if value.is_finite() {
            (value as i64) as u8
        } else {
            0
        };
        Some(Ok(IndexedWrite {
            buffer: self.buffer,
            offset: self.offset + idx,
            len: 1,
            bytes: [byte, 0, 0, 0, 0, 0, 0, 0],
        }))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

thread_local! {
    static BUFFER_LENGTH_KEY: PropertyKey = PropertyKey::from_utf8("length");
}

fn alloc_buffer_view(
    host: &mut dyn BuiltinHost,
    buffer: CellId,
    offset: usize,
    length: usize,
) -> Result<Value, HostError> {
    let intrinsics_proto = host.intrinsics().buffer_proto;
    let proto = if host.is_object(intrinsics_proto) {
        intrinsics_proto
    } else {
        host.intrinsics().object_proto
    };
    let obj = host.alloc_builtin(
        Box::new(NativeBufferData {
            buffer,
            offset,
            length,
        }),
        proto,
    )?;
    let guard = host.roots().pin(obj);
    BUFFER_LENGTH_KEY.with(|key| {
        host.define_own_property(
            obj,
            key,
            PropertyDescriptor {
                value: Some(Value::from_i32(length as i32)),
                writable: Some(false),
                enumerable: Some(false),
                configurable: Some(true),
                ..Default::default()
            },
        )
    })?;
    drop(guard);
    Ok(obj)
}

pub(crate) fn alloc_native_buffer(
    host: &mut dyn BuiltinHost,
    bytes: Vec<u8>,
) -> Result<Value, HostError> {
    let len = bytes.len();
    let ab = atom_builtins::std09_buffers::alloc_array_buffer_bytes(host, bytes)?;
    let guard = host.roots().pin(ab);
    let buffer = ab.as_cell().expect("célula do ArrayBuffer");
    let view = alloc_buffer_view(host, buffer, 0, len)?;
    drop(guard);
    Ok(view)
}

fn native_buffer_view(host: &dyn BuiltinHost, val: Value) -> Option<(CellId, usize, usize)> {
    let cell = val.as_cell()?;
    let HeapCell::Builtin(b) = host.heap().get(cell)?.data() else {
        return None;
    };
    let nb = b.as_any().downcast_ref::<NativeBufferData>()?;
    Some((nb.buffer, nb.offset, nb.length))
}

pub(crate) fn native_buffer_bytes(host: &dyn BuiltinHost, val: Value) -> Option<&[u8]> {
    let (buffer, offset, length) = native_buffer_view(host, val)?;
    atom_builtins::std09_buffers::array_buffer_range(host.heap(), buffer, offset, length)
}

pub(crate) fn encode_utf16_to_utf8(units: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(units.len());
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
            let cp = 0x1_0000u32 + (u32::from(u - 0xD800) << 10) + u32::from(lo - 0xDC00);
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
    bytes
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(units: &[u16]) -> Vec<u8> {
    let n = units.len() / 2;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let hi = hex_nibble(units[i * 2]);
        let lo = hex_nibble(units[i * 2 + 1]);
        out.push((hi << 4) | lo);
    }
    out
}

fn hex_nibble(u: u16) -> u8 {
    if (48..=57).contains(&u) {
        (u - 48) as u8
    } else {
        ((u | 32).saturating_sub(87)) as u8 & 0x0f
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn b64_val(u: u16) -> i8 {
    match u {
        65..=90 => (u - 65) as i8,
        97..=122 => (u - 71) as i8,
        48..=57 => (u + 4) as i8,
        43 => 62,
        47 => 63,
        _ => -1,
    }
}

fn decode_base64(units: &[u16]) -> Vec<u8> {
    let clean: Vec<u16> = units.iter().copied().filter(|&u| u != 61).collect();
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 {
            break;
        }
        let c0 = b64_val(chunk[0]).max(0) as u8;
        let c1 = b64_val(chunk[1]).max(0) as u8;
        out.push((c0 << 2) | (c1 >> 4));
        if let Some(&u2) = chunk.get(2) {
            let c2 = b64_val(u2);
            if c2 >= 0 {
                let c2 = c2 as u8;
                out.push(((c1 & 15) << 4) | (c2 >> 2));
                if let Some(&u3) = chunk.get(3) {
                    let c3 = b64_val(u3);
                    if c3 >= 0 {
                        out.push(((c2 & 3) << 6) | (c3 as u8));
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn extract_bytes_from_value(
    host: &mut dyn BuiltinHost,
    val: Value,
) -> Result<Vec<u8>, HostError> {
    if let Some(bytes) = native_buffer_bytes(host, val) {
        return Ok(bytes.to_vec());
    }
    if let Some(len) = atom_objects::array_length(host.heap(), val) {
        let mut out = Vec::with_capacity(len as usize);
        for idx in 0..len {
            let b = atom_objects::array_get(host.heap(), val, idx)
                .and_then(|x| x.as_f64().ok())
                .map(|n| n as i64 as u8)
                .unwrap_or(0);
            out.push(b);
        }
        return Ok(out);
    }
    if host.is_object(val) {
        let len_val = host.get_property(val, &PropertyKey::from_utf8("length"))?;
        let len = host.to_number(len_val).unwrap_or(0.0).max(0.0) as usize;
        let mut out = Vec::with_capacity(len);
        for idx in 0..len {
            let v = host.get_property(val, &PropertyKey::from_utf8(&idx.to_string()))?;
            let b = v
                .as_f64()
                .ok()
                .or_else(|| host.to_number(v).ok())
                .map(|n| n as i64 as u8)
                .unwrap_or(0);
            out.push(b);
        }
        return Ok(out);
    }
    Ok(Vec::new())
}

fn slice_range(
    len: usize,
    start_val: Option<Value>,
    end_val: Option<Value>,
    host: &mut dyn BuiltinHost,
) -> Result<(usize, usize), HostError> {
    let normalize = |raw: f64, len: usize| -> usize {
        if !raw.is_finite() {
            return if raw.is_sign_negative() { 0 } else { len };
        }
        let i = raw as isize;
        if i < 0 {
            (len as isize + i).max(0) as usize
        } else {
            (i as usize).min(len)
        }
    };
    let start = match start_val {
        Some(v) if !v.is_undefined() => normalize(host.to_number(v)?, len),
        _ => 0,
    };
    let end = match end_val {
        Some(v) if !v.is_undefined() => normalize(host.to_number(v)?, len),
        _ => len,
    };
    Ok((start, end.max(start)))
}

fn encoding_name(host: &mut dyn BuiltinHost, val: Option<Value>) -> Result<String, HostError> {
    let Some(v) = val else {
        return Ok("utf8".to_string());
    };
    if v.is_undefined() || v.is_null() {
        return Ok("utf8".to_string());
    }
    let units = if let Some(u) = host.string_units(v) {
        u
    } else {
        let s = host.to_string(v)?;
        host.string_units(s).unwrap_or_default()
    };
    Ok(String::from_utf16_lossy(&units).to_ascii_lowercase())
}

pub fn install_native_buffer_helpers(ctx: &mut VmContext) -> Result<(), VmError> {
    ctx.register_global_fn("__atom_set_buffer_proto", 1, |host, _this, args| {
        let proto = args.first().copied().unwrap_or(Value::UNDEFINED);
        host.intrinsics_mut().buffer_proto = proto;
        Ok(Value::UNDEFINED)
    })?;

    ctx.register_global_fn("__atom_buf_alloc", 2, |host, _this, args| {
        let size = args
            .first()
            .and_then(|v| host.to_number(*v).ok())
            .unwrap_or(0.0)
            .max(0.0) as usize;
        let fill = args
            .get(1)
            .and_then(|v| host.to_number(*v).ok())
            .map(|n| n as i64 as u8)
            .unwrap_or(0);
        alloc_native_buffer(host, vec![fill; size])
    })?;

    ctx.register_global_fn("__atom_buf_from", 3, |host, _this, args| {
        let val = args.first().copied().unwrap_or(Value::UNDEFINED);
        if let Some(units) = host.string_units(val) {
            let enc = encoding_name(host, args.get(1).copied())?;
            let bytes = match enc.as_str() {
                "hex" => decode_hex(&units),
                "base64" => decode_base64(&units),
                "latin1" | "binary" => units.iter().map(|&u| (u & 0xff) as u8).collect(),
                _ => encode_utf16_to_utf8(&units),
            };
            return alloc_native_buffer(host, bytes);
        }
        let bytes = extract_bytes_from_value(host, val)?;
        alloc_native_buffer(host, bytes)
    })?;

    ctx.register_global_fn("__atom_buf_concat", 2, |host, _this, args| {
        let list = args.first().copied().unwrap_or(Value::UNDEFINED);
        let list_len = atom_objects::array_length(host.heap(), list).unwrap_or(0);
        let mut total = 0usize;
        let mut chunks: Vec<Vec<u8>> = Vec::with_capacity(list_len as usize);
        for idx in 0..list_len {
            let Some(item) = atom_objects::array_get(host.heap(), list, idx) else {
                continue;
            };
            let bytes = extract_bytes_from_value(host, item)?;
            total += bytes.len();
            chunks.push(bytes);
        }
        let target_len = match args.get(1).copied() {
            Some(v) if !v.is_undefined() => {
                host.to_number(v).unwrap_or(total as f64).max(0.0) as usize
            }
            _ => total,
        };
        let mut out = Vec::with_capacity(target_len);
        for chunk in chunks {
            if out.len() >= target_len {
                break;
            }
            let take = (target_len - out.len()).min(chunk.len());
            out.extend_from_slice(&chunk[..take]);
        }
        if out.len() < target_len {
            out.resize(target_len, 0);
        }
        alloc_native_buffer(host, out)
    })?;

    ctx.register_global_fn("__atom_buf_tostring", 4, |host, _this, args| {
        let buf_val = args.first().copied().unwrap_or(Value::UNDEFINED);
        let enc = encoding_name(host, args.get(1).copied())?;
        let (start, end) = {
            let len = native_buffer_bytes(host, buf_val)
                .map(|b| b.len())
                .unwrap_or(0);
            slice_range(len, args.get(2).copied(), args.get(3).copied(), host)?
        };
        let bytes = native_buffer_bytes(host, buf_val)
            .map(|b| b[start..end].to_vec())
            .unwrap_or_default();
        match enc.as_str() {
            "hex" => host.intern_utf8(&encode_hex(&bytes)),
            "base64" => host.intern_utf8(&encode_base64(&bytes)),
            "latin1" | "binary" => {
                let units: Vec<u16> = bytes.iter().map(|&b| u16::from(b)).collect();
                host.intern_utf16(&units)
            }
            _ => {
                if bytes.is_ascii() {
                    let units: Vec<u16> = bytes.iter().map(|&b| u16::from(b)).collect();
                    host.intern_utf16(&units)
                } else {
                    let units: Vec<u16> = String::from_utf8_lossy(&bytes).encode_utf16().collect();
                    host.intern_utf16(&units)
                }
            }
        }
    })?;

    ctx.register_global_fn("__atom_buf_slice", 3, |host, _this, args| {
        let buf_val = args.first().copied().unwrap_or(Value::UNDEFINED);
        let Some((buffer, base, len)) = native_buffer_view(host, buf_val) else {
            return alloc_native_buffer(host, Vec::new());
        };
        let (start, end) = slice_range(len, args.get(1).copied(), args.get(2).copied(), host)?;
        alloc_buffer_view(host, buffer, base + start, end - start)
    })?;

    ctx.register_global_fn("__atom_buf_buffer", 1, |host, _this, args| {
        let buf_val = args.first().copied().unwrap_or(Value::UNDEFINED);
        let Some((buffer, _, _)) = native_buffer_view(host, buf_val) else {
            return Ok(Value::UNDEFINED);
        };
        Ok(Value::from_cell(buffer))
    })?;

    ctx.register_global_fn("__atom_buf_offset", 1, |host, _this, args| {
        let buf_val = args.first().copied().unwrap_or(Value::UNDEFINED);
        let offset = native_buffer_view(host, buf_val)
            .map(|(_, offset, _)| offset)
            .unwrap_or(0);
        Ok(Value::from_f64(offset as f64))
    })?;

    ctx.register_global_fn("__atom_buf_from_ab", 3, |host, _this, args| {
        let ab = args.first().copied().unwrap_or(Value::UNDEFINED);
        let Some((buffer, byte_len)) =
            atom_builtins::std09_buffers::array_buffer_cell_and_len(host.heap(), ab)
        else {
            return Err(HostError::TypeError("Expected ArrayBuffer".to_string()));
        };
        let offset = match args.get(1).copied() {
            Some(v) if !v.is_undefined() => host.to_number(v)?.max(0.0).trunc() as usize,
            _ => 0,
        };
        if offset > byte_len {
            return Err(HostError::RangeError(
                "byteOffset is outside the bounds of the ArrayBuffer".to_string(),
            ));
        }
        let length = match args.get(2).copied() {
            Some(v) if !v.is_undefined() => host.to_number(v)?.max(0.0).trunc() as usize,
            _ => byte_len - offset,
        };
        if offset.saturating_add(length) > byte_len {
            return Err(HostError::RangeError(
                "length is outside the bounds of the ArrayBuffer".to_string(),
            ));
        }
        alloc_buffer_view(host, buffer, offset, length)
    })?;

    Ok(())
}
