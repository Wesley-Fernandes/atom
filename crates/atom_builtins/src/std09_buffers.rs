use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{
    BuiltinHost, BuiltinPayload, HeapCell, HostError, IndexedWrite, JsHeap, PropertyKey,
};
use atom_value::{CellId, Value};

use crate::helpers::{
    key, set_ctor_prop, set_data_prop, set_fn, to_int32, to_integer_or_infinity, to_length,
    to_uint32,
};

#[derive(Debug)]
pub struct ArrayBufferData {
    pub bytes: Vec<u8>,
    pub detached: bool,
    pub max_byte_length: Option<usize>,
    pub shared: bool,
}

impl BuiltinPayload for ArrayBufferData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn write_bytes_at(&mut self, offset: usize, bytes: &[u8]) -> Result<bool, HostError> {
        if self.detached {
            return Err(HostError::TypeError("ArrayBuffer is detached".to_string()));
        }
        let Some(end) = offset.checked_add(bytes.len()) else {
            return Ok(false);
        };
        if end > self.bytes.len() {
            return Ok(false);
        }
        self.bytes[offset..end].copy_from_slice(bytes);
        Ok(true)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedArrayKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
}

impl TypedArrayKind {
    pub fn elem_size(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8Array",
            Self::Uint8 => "Uint8Array",
            Self::Uint8Clamped => "Uint8ClampedArray",
            Self::Int16 => "Int16Array",
            Self::Uint16 => "Uint16Array",
            Self::Int32 => "Int32Array",
            Self::Uint32 => "Uint32Array",
            Self::Float32 => "Float32Array",
            Self::Float64 => "Float64Array",
        }
    }
}

#[derive(Debug)]
pub struct TypedArrayData {
    pub kind: TypedArrayKind,
    pub buffer: CellId,
    pub byte_offset: usize,
    pub length: usize,
}

impl BuiltinPayload for TypedArrayData {
    fn trace(&self, tracer: &mut Tracer) {
        tracer.mark(self.buffer);
    }
    fn supports_indexed(&self) -> bool {
        true
    }
    fn indexed_get(&self, heap: &JsHeap, index: u32) -> Option<Result<Value, HostError>> {
        let index = index as usize;
        if index >= self.length {
            return Some(Ok(Value::UNDEFINED));
        }
        let Some(c) = heap.get(self.buffer) else {
            return Some(Ok(Value::UNDEFINED));
        };
        let HeapCell::Builtin(b) = c.data() else {
            return Some(Ok(Value::UNDEFINED));
        };
        let Some(ab) = b.as_any().downcast_ref::<ArrayBufferData>() else {
            return Some(Ok(Value::UNDEFINED));
        };
        if ab.detached {
            return Some(Ok(Value::UNDEFINED));
        }
        let es = self.kind.elem_size();
        let p = self.byte_offset + index * es;
        if p + es > ab.bytes.len() {
            return Some(Ok(Value::UNDEFINED));
        }
        let s = &ab.bytes[p..p + es];
        let number = match self.kind {
            TypedArrayKind::Int8 => f64::from(s[0] as i8),
            TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => f64::from(s[0]),
            TypedArrayKind::Int16 => f64::from(i16::from_le_bytes([s[0], s[1]])),
            TypedArrayKind::Uint16 => f64::from(u16::from_le_bytes([s[0], s[1]])),
            TypedArrayKind::Int32 => f64::from(i32::from_le_bytes([s[0], s[1], s[2], s[3]])),
            TypedArrayKind::Uint32 => f64::from(u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
            TypedArrayKind::Float32 => f64::from(f32::from_le_bytes([s[0], s[1], s[2], s[3]])),
            TypedArrayKind::Float64 => {
                f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
            }
        };
        Some(Ok(Value::from_f64(number)))
    }
    fn indexed_write(&self, index: u32, val: f64) -> Option<Result<IndexedWrite, HostError>> {
        let index = index as usize;
        if index >= self.length {
            return Some(Ok(IndexedWrite {
                buffer: self.buffer,
                offset: 0,
                len: 0,
                bytes: [0; 8],
            }));
        }
        let es = self.kind.elem_size();
        let mut bytes = [0u8; 8];
        match self.kind {
            TypedArrayKind::Int8 => bytes[0] = wrap_int8(val) as u8,
            TypedArrayKind::Uint8 => bytes[0] = wrap_uint8(val),
            TypedArrayKind::Uint8Clamped => {
                bytes[0] = if val.is_nan() {
                    0
                } else {
                    val.round().clamp(0.0, 255.0) as u8
                };
            }
            TypedArrayKind::Int16 => bytes[..2].copy_from_slice(&wrap_int16(val).to_le_bytes()),
            TypedArrayKind::Uint16 => bytes[..2].copy_from_slice(&wrap_uint16(val).to_le_bytes()),
            TypedArrayKind::Int32 => bytes[..4].copy_from_slice(&wrap_int32(val).to_le_bytes()),
            TypedArrayKind::Uint32 => bytes[..4].copy_from_slice(&wrap_uint32(val).to_le_bytes()),
            TypedArrayKind::Float32 => bytes[..4].copy_from_slice(&(val as f32).to_le_bytes()),
            TypedArrayKind::Float64 => bytes[..8].copy_from_slice(&val.to_le_bytes()),
        }
        Some(Ok(IndexedWrite {
            buffer: self.buffer,
            offset: self.byte_offset + index * es,
            len: es as u8,
            bytes,
        }))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug)]
pub struct DataViewData {
    pub buffer: CellId,
    pub byte_offset: usize,
    pub byte_length: usize,
}

impl BuiltinPayload for DataViewData {
    fn trace(&self, tracer: &mut Tracer) {
        tracer.mark(self.buffer);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn install_buffers(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();

    let ab_proto = host.intrinsics().array_buffer_proto;
    set_fn(host, ab_proto, "slice", 2, ab_slice)?;
    set_fn(host, ab_proto, "resize", 1, ab_resize)?;
    set_fn(host, ab_proto, "transfer", 1, ab_transfer)?;
    let ab_ctor = set_ctor_prop(host, global, "ArrayBuffer", 1, array_buffer_ctor, ab_proto)?;
    let ab_g = host.roots().pin(ab_ctor);
    set_fn(host, ab_ctor, "isView", 1, ab_is_view)?;
    drop(ab_g);

    let sab_proto = host.intrinsics().shared_array_buffer_proto;
    set_fn(host, sab_proto, "slice", 2, ab_slice)?;
    let _ = set_ctor_prop(host, global, "SharedArrayBuffer", 1, sab_ctor, sab_proto)?;

    let dv_proto = host.intrinsics().data_view_proto;
    set_fn(host, dv_proto, "getInt8", 1, dv_get_i8)?;
    set_fn(host, dv_proto, "setInt8", 2, dv_set_i8)?;
    set_fn(host, dv_proto, "getUint8", 1, dv_get_u8)?;
    set_fn(host, dv_proto, "setUint8", 2, dv_set_u8)?;
    set_fn(host, dv_proto, "getInt16", 1, dv_get_i16)?;
    set_fn(host, dv_proto, "setInt16", 2, dv_set_i16)?;
    set_fn(host, dv_proto, "getUint16", 1, dv_get_u16)?;
    set_fn(host, dv_proto, "setUint16", 2, dv_set_u16)?;
    set_fn(host, dv_proto, "getInt32", 1, dv_get_i32)?;
    set_fn(host, dv_proto, "setInt32", 2, dv_set_i32)?;
    set_fn(host, dv_proto, "getUint32", 1, dv_get_u32)?;
    set_fn(host, dv_proto, "setUint32", 2, dv_set_u32)?;
    set_fn(host, dv_proto, "getFloat32", 1, dv_get_f32)?;
    set_fn(host, dv_proto, "setFloat32", 2, dv_set_f32)?;
    set_fn(host, dv_proto, "getFloat64", 1, dv_get_f64)?;
    set_fn(host, dv_proto, "setFloat64", 2, dv_set_f64)?;
    let _ = set_ctor_prop(host, global, "DataView", 1, data_view_ctor, dv_proto)?;

    install_typed_arrays(host)?;
    install_atomics(host)?;
    Ok(())
}

fn alloc_ab(
    host: &mut dyn BuiltinHost,
    len: usize,
    max: Option<usize>,
    shared: bool,
) -> Result<Value, HostError> {
    alloc_ab_with_bytes(host, vec![0u8; len], max, shared)
}

fn alloc_ab_with_bytes(
    host: &mut dyn BuiltinHost,
    bytes: Vec<u8>,
    max: Option<usize>,
    shared: bool,
) -> Result<Value, HostError> {
    let len = bytes.len();
    let proto = if shared {
        host.intrinsics().shared_array_buffer_proto
    } else {
        host.intrinsics().array_buffer_proto
    };
    let obj = host.alloc_builtin(
        Box::new(ArrayBufferData {
            bytes,
            detached: false,
            max_byte_length: max,
            shared,
        }),
        proto,
    )?;
    let g = host.roots().pin(obj);
    set_data_prop(
        host,
        obj,
        "byteLength",
        Value::from_f64(len as f64),
        false,
        false,
        true,
    )?;
    set_data_prop(host, obj, "detached", Value::FALSE, false, false, true)?;
    drop(g);
    Ok(obj)
}

/// Cria um `ArrayBuffer` comuns que passa a ser dono dos bytes dados.
pub fn alloc_array_buffer_bytes(
    host: &mut dyn BuiltinHost,
    bytes: Vec<u8>,
) -> Result<Value, HostError> {
    alloc_ab_with_bytes(host, bytes, None, false)
}

/// Célula e comprimento de um `ArrayBuffer` vivo (não destachado).
pub fn array_buffer_cell_and_len(heap: &JsHeap, value: Value) -> Option<(CellId, usize)> {
    let cell = value.as_cell()?;
    let HeapCell::Builtin(b) = heap.get(cell)?.data() else {
        return None;
    };
    let ab = b.as_any().downcast_ref::<ArrayBufferData>()?;
    if ab.detached {
        return None;
    }
    Some((cell, ab.bytes.len()))
}

/// Fatia de bytes de um `ArrayBuffer` sem copiar.
pub fn array_buffer_range<'a>(
    heap: &'a JsHeap,
    buffer: CellId,
    offset: usize,
    len: usize,
) -> Option<&'a [u8]> {
    let HeapCell::Builtin(b) = heap.get(buffer)?.data() else {
        return None;
    };
    let ab = b.as_any().downcast_ref::<ArrayBufferData>()?;
    if ab.detached {
        return None;
    }
    let end = offset.checked_add(len)?;
    ab.bytes.get(offset..end)
}

fn array_buffer_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let len = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let max = if let Some(opts) = args.get(1).copied().filter(|v| host.is_object(*v)) {
        let m = host.get_property(opts, &key("maxByteLength"))?;
        if m.is_undefined() {
            None
        } else {
            Some(to_length(host, m)?)
        }
    } else {
        None
    };
    if let Some(m) = max {
        if len > m {
            return Err(HostError::RangeError(
                "byteLength exceeds maxByteLength".to_string(),
            ));
        }
    }
    alloc_ab(host, len, max, false)
}

fn sab_ctor(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let len = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    alloc_ab(host, len, None, true)
}

fn ab_is_view(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let v = args.first().copied().unwrap_or(Value::UNDEFINED);
    let is_v = v
        .as_cell()
        .and_then(|c| host.heap().get(c))
        .is_some_and(|c| match c.data() {
            HeapCell::Builtin(b) => {
                b.as_any().is::<TypedArrayData>() || b.as_any().is::<DataViewData>()
            }
            _ => false,
        });
    Ok(Value::from_bool(is_v))
}

fn get_ab_id(host: &dyn BuiltinHost, val: Value) -> Result<CellId, HostError> {
    let id = val
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected ArrayBuffer".to_string()))?;
    match host.heap().get(id).map(|c| c.data()) {
        Some(HeapCell::Builtin(b)) if b.as_any().is::<ArrayBufferData>() => Ok(id),
        _ => Err(HostError::TypeError("Expected ArrayBuffer".to_string())),
    }
}

fn ab_slice(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let id = get_ab_id(host, this)?;
    let (len, detached, shared) = {
        let c = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let ab = b.as_any().downcast_ref::<ArrayBufferData>().expect("AB");
        (ab.bytes.len(), ab.detached, ab.shared)
    };
    if detached {
        return Err(HostError::TypeError("ArrayBuffer is detached".to_string()));
    }
    let start = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            let r = to_integer_or_infinity(host, v)?;
            if r < 0.0 {
                len.saturating_sub((-r) as usize)
            } else {
                (r as usize).min(len)
            }
        }
        _ => 0,
    };
    let end = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => {
            let r = to_integer_or_infinity(host, v)?;
            if r < 0.0 {
                len.saturating_sub((-r) as usize)
            } else {
                (r as usize).min(len)
            }
        }
        _ => len,
    };
    let new_len = end.saturating_sub(start);
    let sliced = {
        let c = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let ab = b.as_any().downcast_ref::<ArrayBufferData>().expect("AB");
        ab.bytes[start..start + new_len].to_vec()
    };
    let out = alloc_ab(host, new_len, None, shared)?;
    let out_id = out.as_cell().expect("cell");
    if let HeapCell::Builtin(b) = host.heap_mut().get_mut(out_id).expect("alive").data_mut() {
        b.as_any_mut()
            .downcast_mut::<ArrayBufferData>()
            .expect("AB")
            .bytes = sliced;
    }
    Ok(out)
}

fn ab_resize(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let id = get_ab_id(host, this)?;
    let new_len = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let c = host.heap_mut().get_mut(id).expect("alive");
    if let HeapCell::Builtin(b) = c.data_mut() {
        let ab = b
            .as_any_mut()
            .downcast_mut::<ArrayBufferData>()
            .expect("AB");
        if ab.detached {
            return Err(HostError::TypeError("ArrayBuffer is detached".to_string()));
        }
        let max = ab
            .max_byte_length
            .ok_or_else(|| HostError::TypeError("ArrayBuffer is not resizable".to_string()))?;
        if new_len > max {
            return Err(HostError::RangeError(
                "New length exceeds maxByteLength".to_string(),
            ));
        }
        ab.bytes.resize(new_len, 0);
    }
    set_data_prop(
        host,
        this,
        "byteLength",
        Value::from_f64(new_len as f64),
        false,
        false,
        true,
    )?;
    Ok(Value::UNDEFINED)
}

pub fn detach_array_buffer(host: &mut dyn BuiltinHost, buf: Value) -> Result<(), HostError> {
    let id = get_ab_id(host, buf)?;
    let c = host.heap_mut().get_mut(id).expect("alive");
    if let HeapCell::Builtin(b) = c.data_mut() {
        let ab = b
            .as_any_mut()
            .downcast_mut::<ArrayBufferData>()
            .expect("AB");
        if ab.shared {
            return Err(HostError::TypeError(
                "Cannot detach SharedArrayBuffer".to_string(),
            ));
        }
        ab.bytes.clear();
        ab.detached = true;
    }
    set_data_prop(
        host,
        buf,
        "byteLength",
        Value::from_i32(0),
        false,
        false,
        true,
    )?;
    set_data_prop(host, buf, "detached", Value::TRUE, false, false, true)?;
    Ok(())
}

fn ab_transfer(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let id = get_ab_id(host, this)?;
    let (old_bytes, detached, shared) = {
        let c = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let ab = b.as_any().downcast_ref::<ArrayBufferData>().expect("AB");
        (ab.bytes.clone(), ab.detached, ab.shared)
    };
    if detached || shared {
        return Err(HostError::TypeError("Cannot transfer buffer".to_string()));
    }
    let new_len = match args.first().copied() {
        Some(v) if !v.is_undefined() => to_length(host, v)?,
        _ => old_bytes.len(),
    };
    detach_array_buffer(host, this)?;
    let out = alloc_ab(host, new_len, None, false)?;
    let out_id = out.as_cell().expect("cell");
    if let HeapCell::Builtin(b) = host.heap_mut().get_mut(out_id).expect("alive").data_mut() {
        let ab = b
            .as_any_mut()
            .downcast_mut::<ArrayBufferData>()
            .expect("AB");
        let copy_len = old_bytes.len().min(new_len);
        ab.bytes[..copy_len].copy_from_slice(&old_bytes[..copy_len]);
    }
    Ok(out)
}

fn data_view_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let buf = args.first().copied().unwrap_or(Value::UNDEFINED);
    let buf_id = get_ab_id(host, buf)?;
    let buf_len = {
        let c = host.heap().get(buf_id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let ab = b.as_any().downcast_ref::<ArrayBufferData>().expect("AB");
        if ab.detached {
            return Err(HostError::TypeError("ArrayBuffer is detached".to_string()));
        }
        ab.bytes.len()
    };
    let offset = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => to_length(host, v)?,
        _ => 0,
    };
    if offset > buf_len {
        return Err(HostError::RangeError(
            "DataView byteOffset out of bounds".to_string(),
        ));
    }
    let byte_length = match args.get(2).copied() {
        Some(v) if !v.is_undefined() => to_length(host, v)?,
        _ => buf_len - offset,
    };
    if offset + byte_length > buf_len {
        return Err(HostError::RangeError(
            "DataView byteLength out of bounds".to_string(),
        ));
    }
    let proto = host.intrinsics().data_view_proto;
    let dv = host.alloc_builtin(
        Box::new(DataViewData {
            buffer: buf_id,
            byte_offset: offset,
            byte_length,
        }),
        proto,
    )?;
    let g = host.roots().pin(dv);
    set_data_prop(host, dv, "buffer", buf, false, false, true)?;
    set_data_prop(
        host,
        dv,
        "byteOffset",
        Value::from_f64(offset as f64),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        dv,
        "byteLength",
        Value::from_f64(byte_length as f64),
        false,
        false,
        true,
    )?;
    drop(g);
    Ok(dv)
}

fn dv_bytes(
    host: &mut dyn BuiltinHost,
    this: Value,
    offset: usize,
    size: usize,
) -> Result<(&mut [u8], usize), HostError> {
    let id = this
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected DataView".to_string()))?;
    let (buf_id, base, len) = {
        let c = host
            .heap()
            .get(id)
            .ok_or_else(|| HostError::TypeError("Expected DataView".to_string()))?;
        let HeapCell::Builtin(b) = c.data() else {
            return Err(HostError::TypeError("Expected DataView".to_string()));
        };
        let dv = b
            .as_any()
            .downcast_ref::<DataViewData>()
            .ok_or_else(|| HostError::TypeError("Expected DataView".to_string()))?;
        (dv.buffer, dv.byte_offset, dv.byte_length)
    };
    if offset.checked_add(size).is_none_or(|end| end > len) {
        return Err(HostError::RangeError(
            "Offset is outside the bounds of the DataView".to_string(),
        ));
    }
    let c = host
        .heap_mut()
        .get_mut(buf_id)
        .ok_or_else(|| HostError::TypeError("Detached buffer".to_string()))?;
    let HeapCell::Builtin(b) = c.data_mut() else {
        return Err(HostError::TypeError("Invalid buffer".to_string()));
    };
    let ab = b
        .as_any_mut()
        .downcast_mut::<ArrayBufferData>()
        .expect("AB");
    if ab.detached || base + offset + size > ab.bytes.len() {
        return Err(HostError::TypeError(
            "ArrayBuffer is detached or out of bounds".to_string(),
        ));
    }
    Ok((&mut ab.bytes[base + offset..base + offset + size], size))
}

fn dv_get_i8(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let (slice, _) = dv_bytes(host, this, off, 1)?;
    Ok(Value::from_i32(i32::from(slice[0] as i8)))
}
fn dv_set_i8(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_int32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))? as i8 as u8;
    let (slice, _) = dv_bytes(host, this, off, 1)?;
    slice[0] = val;
    Ok(Value::UNDEFINED)
}
fn dv_get_u8(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let (slice, _) = dv_bytes(host, this, off, 1)?;
    Ok(Value::from_i32(i32::from(slice[0])))
}
fn dv_set_u8(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_uint32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))? as u8;
    let (slice, _) = dv_bytes(host, this, off, 1)?;
    slice[0] = val;
    Ok(Value::UNDEFINED)
}
fn dv_get_i16(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(1).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 2)?;
    let v = if le {
        i16::from_le_bytes([s[0], s[1]])
    } else {
        i16::from_be_bytes([s[0], s[1]])
    };
    Ok(Value::from_i32(i32::from(v)))
}
fn dv_set_i16(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_int32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))? as i16;
    let le = args.get(2).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 2)?;
    s.copy_from_slice(&if le {
        val.to_le_bytes()
    } else {
        val.to_be_bytes()
    });
    Ok(Value::UNDEFINED)
}
fn dv_get_u16(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(1).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 2)?;
    let v = if le {
        u16::from_le_bytes([s[0], s[1]])
    } else {
        u16::from_be_bytes([s[0], s[1]])
    };
    Ok(Value::from_i32(i32::from(v)))
}
fn dv_set_u16(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_uint32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))? as u16;
    let le = args.get(2).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 2)?;
    s.copy_from_slice(&if le {
        val.to_le_bytes()
    } else {
        val.to_be_bytes()
    });
    Ok(Value::UNDEFINED)
}
fn dv_get_i32(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(1).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 4)?;
    let b = [s[0], s[1], s[2], s[3]];
    Ok(Value::from_i32(if le {
        i32::from_le_bytes(b)
    } else {
        i32::from_be_bytes(b)
    }))
}
fn dv_set_i32(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_int32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(2).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 4)?;
    s.copy_from_slice(&if le {
        val.to_le_bytes()
    } else {
        val.to_be_bytes()
    });
    Ok(Value::UNDEFINED)
}
fn dv_get_u32(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(1).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 4)?;
    let b = [s[0], s[1], s[2], s[3]];
    Ok(Value::from_f64(f64::from(if le {
        u32::from_le_bytes(b)
    } else {
        u32::from_be_bytes(b)
    })))
}
fn dv_set_u32(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_uint32(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(2).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 4)?;
    s.copy_from_slice(&if le {
        val.to_le_bytes()
    } else {
        val.to_be_bytes()
    });
    Ok(Value::UNDEFINED)
}
fn dv_get_f32(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(1).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 4)?;
    let b = [s[0], s[1], s[2], s[3]];
    Ok(Value::from_f64(f64::from(if le {
        f32::from_le_bytes(b)
    } else {
        f32::from_be_bytes(b)
    })))
}
fn dv_set_f32(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = host.to_number(args.get(1).copied().unwrap_or(Value::UNDEFINED))? as f32;
    let le = args.get(2).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 4)?;
    s.copy_from_slice(&if le {
        val.to_le_bytes()
    } else {
        val.to_be_bytes()
    });
    Ok(Value::UNDEFINED)
}
fn dv_get_f64(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(1).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 8)?;
    let b = [s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]];
    Ok(Value::from_f64(if le {
        f64::from_le_bytes(b)
    } else {
        f64::from_be_bytes(b)
    }))
}
fn dv_set_f64(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let off = to_length(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = host.to_number(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let le = args.get(2).is_some_and(|v| host.to_boolean(*v));
    let (s, _) = dv_bytes(host, this, off, 8)?;
    s.copy_from_slice(&if le {
        val.to_le_bytes()
    } else {
        val.to_be_bytes()
    });
    Ok(Value::UNDEFINED)
}

fn install_typed_arrays(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let obj_proto = host.intrinsics().object_proto;
    let kinds = [
        (
            TypedArrayKind::Int8,
            ta_i8_ctor as fn(&mut dyn BuiltinHost, Value, &[Value]) -> Result<Value, HostError>,
        ),
        (TypedArrayKind::Uint8, ta_u8_ctor),
        (TypedArrayKind::Uint8Clamped, ta_u8c_ctor),
        (TypedArrayKind::Int16, ta_i16_ctor),
        (TypedArrayKind::Uint16, ta_u16_ctor),
        (TypedArrayKind::Int32, ta_i32_ctor),
        (TypedArrayKind::Uint32, ta_u32_ctor),
        (TypedArrayKind::Float32, ta_f32_ctor),
        (TypedArrayKind::Float64, ta_f64_ctor),
    ];
    for (kind, ctor_fn) in kinds {
        let proto = host.alloc_object(obj_proto)?;
        let pg = host.roots().pin(proto);
        set_data_prop(
            host,
            proto,
            "BYTES_PER_ELEMENT",
            Value::from_i32(kind.elem_size() as i32),
            false,
            false,
            false,
        )?;
        set_fn(host, proto, "subarray", 2, ta_subarray)?;
        set_fn(host, proto, "set", 1, ta_set)?;
        let ctor = set_ctor_prop(host, global, kind.name(), 3, ctor_fn, proto)?;
        set_data_prop(
            host,
            ctor,
            "BYTES_PER_ELEMENT",
            Value::from_i32(kind.elem_size() as i32),
            false,
            false,
            false,
        )?;
        drop(pg);
    }
    Ok(())
}

fn create_typed_array(
    host: &mut dyn BuiltinHost,
    kind: TypedArrayKind,
    args: &[Value],
) -> Result<Value, HostError> {
    let first = args.first().copied().unwrap_or(Value::UNDEFINED);
    let es = kind.elem_size();
    let (buf, offset, len) = if let Ok(ab_id) = get_ab_id(host, first) {
        let byte_len = {
            let c = host.heap().get(ab_id).expect("alive");
            let HeapCell::Builtin(b) = c.data() else {
                unreachable!()
            };
            let ab = b.as_any().downcast_ref::<ArrayBufferData>().expect("AB");
            if ab.detached {
                return Err(HostError::TypeError("Detached buffer".to_string()));
            }
            ab.bytes.len()
        };
        let off = args
            .get(1)
            .map(|&v| to_length(host, v))
            .transpose()?
            .unwrap_or(0);
        if off % es != 0 || off > byte_len {
            return Err(HostError::RangeError(
                "Invalid TypedArray byteOffset".to_string(),
            ));
        }
        let len = match args.get(2).copied() {
            Some(v) if !v.is_undefined() => to_length(host, v)?,
            _ => (byte_len - off) / es,
        };
        if off + len * es > byte_len {
            return Err(HostError::RangeError(
                "Invalid TypedArray length".to_string(),
            ));
        }
        (first, off, len)
    } else if host.is_object(first) {
        let len_v = host.get_property(first, &key("length"))?;
        let src_len = to_length(host, len_v)?;
        let buf = alloc_ab(host, src_len * es, None, false)?;
        let bg = host.roots().pin(buf);
        let ta = alloc_ta_obj(host, kind, buf, 0, src_len)?;
        let tg = host.roots().pin(ta);
        for i in 0..src_len {
            let v = host.get_property(first, &PropertyKey::from_utf8(&i.to_string()))?;
            let n = host.to_number(v)?;
            write_ta_elem(host, ta, i, n)?;
        }
        drop(tg);
        drop(bg);
        return Ok(ta);
    } else {
        let len = if first.is_undefined() {
            0
        } else {
            to_length(host, first)?
        };
        let buf = alloc_ab(host, len * es, None, false)?;
        (buf, 0, len)
    };
    let bg = host.roots().pin(buf);
    let ta = alloc_ta_obj(host, kind, buf, offset, len)?;
    drop(bg);
    Ok(ta)
}

fn alloc_ta_obj(
    host: &mut dyn BuiltinHost,
    kind: TypedArrayKind,
    buf: Value,
    offset: usize,
    len: usize,
) -> Result<Value, HostError> {
    let buf_id = buf.as_cell().expect("cell");
    let ctor = host.get_property(host.global_object(), &key(kind.name()))?;
    let proto = host.get_property(ctor, &key("prototype"))?;
    let obj = host.alloc_builtin(
        Box::new(TypedArrayData {
            kind,
            buffer: buf_id,
            byte_offset: offset,
            length: len,
        }),
        proto,
    )?;
    let g = host.roots().pin(obj);
    set_data_prop(host, obj, "buffer", buf, false, false, true)?;
    set_data_prop(
        host,
        obj,
        "byteOffset",
        Value::from_f64(offset as f64),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "byteLength",
        Value::from_f64((len * kind.elem_size()) as f64),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "length",
        Value::from_f64(len as f64),
        false,
        false,
        true,
    )?;
    drop(g);
    Ok(obj)
}

pub fn read_ta_elem(host: &dyn BuiltinHost, ta: Value, index: usize) -> Result<f64, HostError> {
    let id = ta
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected TypedArray".to_string()))?;
    let (kind, buf_id, off, len) = {
        let c = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let t = b.as_any().downcast_ref::<TypedArrayData>().expect("TA");
        (t.kind, t.buffer, t.byte_offset, t.length)
    };
    if index >= len {
        return Ok(f64::NAN);
    }
    let c = host.heap().get(buf_id).expect("alive");
    let HeapCell::Builtin(b) = c.data() else {
        unreachable!()
    };
    let ab = b.as_any().downcast_ref::<ArrayBufferData>().expect("AB");
    if ab.detached {
        return Err(HostError::TypeError("ArrayBuffer is detached".to_string()));
    }
    let p = off + index * kind.elem_size();
    let s = &ab.bytes[p..p + kind.elem_size()];
    Ok(match kind {
        TypedArrayKind::Int8 => f64::from(s[0] as i8),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => f64::from(s[0]),
        TypedArrayKind::Int16 => f64::from(i16::from_le_bytes([s[0], s[1]])),
        TypedArrayKind::Uint16 => f64::from(u16::from_le_bytes([s[0], s[1]])),
        TypedArrayKind::Int32 => f64::from(i32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        TypedArrayKind::Uint32 => f64::from(u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        TypedArrayKind::Float32 => f64::from(f32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        TypedArrayKind::Float64 => {
            f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
        }
    })
}

pub fn write_ta_elem(
    host: &mut dyn BuiltinHost,
    ta: Value,
    index: usize,
    val: f64,
) -> Result<(), HostError> {
    let id = ta
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected TypedArray".to_string()))?;
    let (kind, buf_id, off, len) = {
        let c = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let t = b.as_any().downcast_ref::<TypedArrayData>().expect("TA");
        (t.kind, t.buffer, t.byte_offset, t.length)
    };
    if index >= len {
        return Ok(());
    }
    let c = host.heap_mut().get_mut(buf_id).expect("alive");
    let HeapCell::Builtin(b) = c.data_mut() else {
        unreachable!()
    };
    let ab = b
        .as_any_mut()
        .downcast_mut::<ArrayBufferData>()
        .expect("AB");
    if ab.detached {
        return Err(HostError::TypeError("ArrayBuffer is detached".to_string()));
    }
    let p = off + index * kind.elem_size();
    let s = &mut ab.bytes[p..p + kind.elem_size()];
    match kind {
        TypedArrayKind::Int8 => s[0] = wrap_int8(val) as u8,
        TypedArrayKind::Uint8 => s[0] = wrap_uint8(val),
        TypedArrayKind::Uint8Clamped => {
            s[0] = if val.is_nan() {
                0
            } else {
                val.round().clamp(0.0, 255.0) as u8
            }
        }
        TypedArrayKind::Int16 => s.copy_from_slice(&wrap_int16(val).to_le_bytes()),
        TypedArrayKind::Uint16 => s.copy_from_slice(&wrap_uint16(val).to_le_bytes()),
        TypedArrayKind::Int32 => s.copy_from_slice(&wrap_int32(val).to_le_bytes()),
        TypedArrayKind::Uint32 => s.copy_from_slice(&wrap_uint32(val).to_le_bytes()),
        TypedArrayKind::Float32 => s.copy_from_slice(&(val as f32).to_le_bytes()),
        TypedArrayKind::Float64 => s.copy_from_slice(&val.to_le_bytes()),
    }
    Ok(())
}

// Conversões inteiras do JS (wrap módulo 2^N) usadas ao gravar em TypedArray.
fn norm_int(val: f64, modulus: f64) -> f64 {
    if !val.is_finite() || val == 0.0 {
        0.0
    } else {
        val.trunc().rem_euclid(modulus)
    }
}

fn wrap_int8(val: f64) -> i8 {
    let m = norm_int(val, 256.0);
    (if m >= 128.0 { m - 256.0 } else { m }) as i8
}

fn wrap_uint8(val: f64) -> u8 {
    norm_int(val, 256.0) as u8
}

fn wrap_int16(val: f64) -> i16 {
    let m = norm_int(val, 65536.0);
    (if m >= 32768.0 { m - 65536.0 } else { m }) as i16
}

fn wrap_uint16(val: f64) -> u16 {
    norm_int(val, 65536.0) as u16
}

fn wrap_int32(val: f64) -> i32 {
    let m = norm_int(val, 4_294_967_296.0);
    (if m >= 2_147_483_648.0 {
        m - 4_294_967_296.0
    } else {
        m
    }) as i32
}

fn wrap_uint32(val: f64) -> u32 {
    norm_int(val, 4_294_967_296.0) as u32
}

macro_rules! ta_ctor {
    ($name:ident, $kind:expr) => {
        fn $name(
            host: &mut dyn BuiltinHost,
            _this: Value,
            args: &[Value],
        ) -> Result<Value, HostError> {
            create_typed_array(host, $kind, args)
        }
    };
}

ta_ctor!(ta_i8_ctor, TypedArrayKind::Int8);
ta_ctor!(ta_u8_ctor, TypedArrayKind::Uint8);
ta_ctor!(ta_u8c_ctor, TypedArrayKind::Uint8Clamped);
ta_ctor!(ta_i16_ctor, TypedArrayKind::Int16);
ta_ctor!(ta_u16_ctor, TypedArrayKind::Uint16);
ta_ctor!(ta_i32_ctor, TypedArrayKind::Int32);
ta_ctor!(ta_u32_ctor, TypedArrayKind::Uint32);
ta_ctor!(ta_f32_ctor, TypedArrayKind::Float32);
ta_ctor!(ta_f64_ctor, TypedArrayKind::Float64);

fn ta_subarray(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let id = this
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected TypedArray".to_string()))?;
    let (kind, buf_id, off, len) = {
        let c = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = c.data() else {
            unreachable!()
        };
        let t = b.as_any().downcast_ref::<TypedArrayData>().expect("TA");
        (t.kind, t.buffer, t.byte_offset, t.length)
    };
    let begin = match args.first().copied() {
        Some(v) if !v.is_undefined() => {
            let r = to_integer_or_infinity(host, v)?;
            if r < 0.0 {
                len.saturating_sub((-r) as usize)
            } else {
                (r as usize).min(len)
            }
        }
        _ => 0,
    };
    let end = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => {
            let r = to_integer_or_infinity(host, v)?;
            if r < 0.0 {
                len.saturating_sub((-r) as usize)
            } else {
                (r as usize).min(len)
            }
        }
        _ => len,
    };
    let new_len = end.saturating_sub(begin);
    alloc_ta_obj(
        host,
        kind,
        Value::from_cell(buf_id),
        off + begin * kind.elem_size(),
        new_len,
    )
}

fn ta_set(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let src = args.first().copied().unwrap_or(Value::UNDEFINED);
    let offset = args
        .get(1)
        .map(|&v| to_length(host, v))
        .transpose()?
        .unwrap_or(0);
    let len_v = host.get_property(src, &key("length"))?;
    let src_len = to_length(host, len_v)?;
    for i in 0..src_len {
        let v = host.get_property(src, &PropertyKey::from_utf8(&i.to_string()))?;
        let n = host.to_number(v)?;
        write_ta_elem(host, this, offset + i, n)?;
    }
    Ok(Value::UNDEFINED)
}

fn install_atomics(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let atomics = host.alloc_object(host.intrinsics().object_proto)?;
    let g = host.roots().pin(atomics);
    set_fn(host, atomics, "load", 2, atomics_load)?;
    set_fn(host, atomics, "store", 3, atomics_store)?;
    set_fn(host, atomics, "add", 3, atomics_add)?;
    set_fn(host, atomics, "sub", 3, atomics_sub)?;
    set_fn(host, atomics, "and", 3, atomics_and)?;
    set_fn(host, atomics, "or", 3, atomics_or)?;
    set_fn(host, atomics, "xor", 3, atomics_xor)?;
    set_fn(host, atomics, "exchange", 3, atomics_exchange)?;
    set_fn(host, atomics, "compareExchange", 4, atomics_cmpxchg)?;
    set_fn(host, atomics, "isLockFree", 1, atomics_is_lock_free)?;
    set_fn(host, atomics, "wait", 4, atomics_wait)?;
    set_fn(host, atomics, "notify", 3, atomics_notify)?;
    set_data_prop(host, global, "Atomics", atomics, true, false, true)?;
    drop(g);
    Ok(())
}

fn atomics_load(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let ta = args.first().copied().unwrap_or(Value::UNDEFINED);
    let idx = to_length(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_f64(read_ta_elem(host, ta, idx)?))
}

fn atomics_store(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let ta = args.first().copied().unwrap_or(Value::UNDEFINED);
    let idx = to_length(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let val = to_integer_or_infinity(host, args.get(2).copied().unwrap_or(Value::UNDEFINED))?;
    write_ta_elem(host, ta, idx, val)?;
    Ok(Value::from_f64(val))
}

fn atomics_rmw(
    host: &mut dyn BuiltinHost,
    args: &[Value],
    op: impl FnOnce(i32, i32) -> i32,
) -> Result<Value, HostError> {
    let ta = args.first().copied().unwrap_or(Value::UNDEFINED);
    let idx = to_length(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let arg = to_int32(host, args.get(2).copied().unwrap_or(Value::UNDEFINED))?;
    let old = read_ta_elem(host, ta, idx)? as i32;
    let next = op(old, arg);
    write_ta_elem(host, ta, idx, f64::from(next))?;
    Ok(Value::from_i32(old))
}

fn atomics_add(host: &mut dyn BuiltinHost, _t: Value, a: &[Value]) -> Result<Value, HostError> {
    atomics_rmw(host, a, i32::wrapping_add)
}
fn atomics_sub(host: &mut dyn BuiltinHost, _t: Value, a: &[Value]) -> Result<Value, HostError> {
    atomics_rmw(host, a, i32::wrapping_sub)
}
fn atomics_and(host: &mut dyn BuiltinHost, _t: Value, a: &[Value]) -> Result<Value, HostError> {
    atomics_rmw(host, a, |x, y| x & y)
}
fn atomics_or(host: &mut dyn BuiltinHost, _t: Value, a: &[Value]) -> Result<Value, HostError> {
    atomics_rmw(host, a, |x, y| x | y)
}
fn atomics_xor(host: &mut dyn BuiltinHost, _t: Value, a: &[Value]) -> Result<Value, HostError> {
    atomics_rmw(host, a, |x, y| x ^ y)
}
fn atomics_exchange(
    host: &mut dyn BuiltinHost,
    _t: Value,
    a: &[Value],
) -> Result<Value, HostError> {
    atomics_rmw(host, a, |_, y| y)
}

fn atomics_cmpxchg(
    host: &mut dyn BuiltinHost,
    _t: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let ta = args.first().copied().unwrap_or(Value::UNDEFINED);
    let idx = to_length(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let expected = to_int32(host, args.get(2).copied().unwrap_or(Value::UNDEFINED))?;
    let repl = to_int32(host, args.get(3).copied().unwrap_or(Value::UNDEFINED))?;
    let old = read_ta_elem(host, ta, idx)? as i32;
    if old == expected {
        write_ta_elem(host, ta, idx, f64::from(repl))?;
    }
    Ok(Value::from_i32(old))
}

fn atomics_is_lock_free(
    host: &mut dyn BuiltinHost,
    _t: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let size = to_int32(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_bool(matches!(size, 1 | 2 | 4 | 8)))
}

fn atomics_wait(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let ta = args.first().copied().unwrap_or(Value::UNDEFINED);
    let idx = to_length(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let expected = to_int32(host, args.get(2).copied().unwrap_or(Value::UNDEFINED))?;
    let cur = read_ta_elem(host, ta, idx)? as i32;
    if cur != expected {
        return host.intern_utf8("not-equal");
    }
    host.intern_utf8("timed-out")
}

fn atomics_notify(
    _host: &mut dyn BuiltinHost,
    _t: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    Ok(Value::from_i32(0))
}
