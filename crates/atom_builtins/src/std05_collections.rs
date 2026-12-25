use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{BuiltinHost, BuiltinPayload, HeapCell, HostError};
use atom_value::{CellId, Value};

use crate::helpers::{same_value_zero, set_ctor_prop, set_fn};

#[derive(Debug, Default)]
pub struct MapData {
    pub entries: Vec<(Value, Value)>,
}

impl BuiltinPayload for MapData {
    fn trace(&self, tracer: &mut Tracer) {
        for &(k, v) in &self.entries {
            tracer.mark_value(k);
            tracer.mark_value(v);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug, Default)]
pub struct SetData {
    pub values: Vec<Value>,
}

impl BuiltinPayload for SetData {
    fn trace(&self, tracer: &mut Tracer) {
        for &v in &self.values {
            tracer.mark_value(v);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug, Default)]
pub struct WeakMapData {
    pub entries: Vec<(CellId, Value)>,
}

impl BuiltinPayload for WeakMapData {
    fn trace(&self, _tracer: &mut Tracer) {
        // Ephemeron: chaves e valores não são marcados diretamente aqui.
    }
    fn trace_ephemerons(&self, out: &mut Vec<(CellId, Value)>) {
        out.extend_from_slice(&self.entries);
    }
    fn sweep_weak(&mut self, alive: &dyn Fn(CellId) -> bool) {
        self.entries.retain(|&(k, _)| alive(k));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug, Default)]
pub struct WeakSetData {
    pub values: Vec<CellId>,
}

impl BuiltinPayload for WeakSetData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn sweep_weak(&mut self, alive: &dyn Fn(CellId) -> bool) {
        self.values.retain(|&id| alive(id));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug)]
pub struct WeakRefData {
    pub target: Option<CellId>,
}

impl BuiltinPayload for WeakRefData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn sweep_weak(&mut self, alive: &dyn Fn(CellId) -> bool) {
        if let Some(id) = self.target {
            if !alive(id) {
                self.target = None;
            }
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug)]
pub struct FinalizationEntry {
    pub target: CellId,
    pub held_value: Value,
    pub unregister_token: Option<CellId>,
}

#[derive(Debug)]
pub struct FinalizationRegistryData {
    pub cleanup_callback: Value,
    pub entries: Vec<FinalizationEntry>,
    pub pending_held: Vec<Value>,
}

impl BuiltinPayload for FinalizationRegistryData {
    fn trace(&self, tracer: &mut Tracer) {
        tracer.mark_value(self.cleanup_callback);
        for entry in &self.entries {
            tracer.mark_value(entry.held_value);
        }
        for &held in &self.pending_held {
            tracer.mark_value(held);
        }
    }
    fn sweep_weak(&mut self, alive: &dyn Fn(CellId) -> bool) {
        let mut kept = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if alive(entry.target) {
                kept.push(entry);
            } else {
                self.pending_held.push(entry.held_value);
            }
        }
        self.entries = kept;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn install_collections(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();

    let map_proto = host.intrinsics().map_proto;
    set_fn(host, map_proto, "get", 1, map_get)?;
    set_fn(host, map_proto, "set", 2, map_set)?;
    set_fn(host, map_proto, "has", 1, map_has)?;
    set_fn(host, map_proto, "delete", 1, map_delete)?;
    set_fn(host, map_proto, "clear", 0, map_clear)?;
    set_fn(host, map_proto, "forEach", 1, map_for_each)?;
    set_fn(host, map_proto, "size", 0, map_size)?;
    let _ = set_ctor_prop(host, global, "Map", 0, map_ctor, map_proto)?;

    let set_proto = host.intrinsics().set_proto;
    set_fn(host, set_proto, "add", 1, set_add)?;
    set_fn(host, set_proto, "has", 1, set_has)?;
    set_fn(host, set_proto, "delete", 1, set_delete)?;
    set_fn(host, set_proto, "clear", 0, set_clear)?;
    set_fn(host, set_proto, "forEach", 1, set_for_each)?;
    set_fn(host, set_proto, "size", 0, set_size)?;
    let _ = set_ctor_prop(host, global, "Set", 0, set_ctor, set_proto)?;

    let wm_proto = host.intrinsics().weakmap_proto;
    set_fn(host, wm_proto, "get", 1, weakmap_get)?;
    set_fn(host, wm_proto, "set", 2, weakmap_set)?;
    set_fn(host, wm_proto, "has", 1, weakmap_has)?;
    set_fn(host, wm_proto, "delete", 1, weakmap_delete)?;
    let _ = set_ctor_prop(host, global, "WeakMap", 0, weakmap_ctor, wm_proto)?;

    let ws_proto = host.intrinsics().weakset_proto;
    set_fn(host, ws_proto, "add", 1, weakset_add)?;
    set_fn(host, ws_proto, "has", 1, weakset_has)?;
    set_fn(host, ws_proto, "delete", 1, weakset_delete)?;
    let _ = set_ctor_prop(host, global, "WeakSet", 0, weakset_ctor, ws_proto)?;

    let wr_proto = host.intrinsics().weakref_proto;
    set_fn(host, wr_proto, "deref", 0, weakref_deref)?;
    let _ = set_ctor_prop(host, global, "WeakRef", 1, weakref_ctor, wr_proto)?;

    let fr_proto = host.intrinsics().finalization_registry_proto;
    set_fn(host, fr_proto, "register", 2, fr_register)?;
    set_fn(host, fr_proto, "unregister", 1, fr_unregister)?;
    set_fn(host, fr_proto, "cleanupSome", 0, fr_cleanup_some)?;
    let _ = set_ctor_prop(host, global, "FinalizationRegistry", 1, fr_ctor, fr_proto)?;

    Ok(())
}

fn payload_ref<T: 'static>(
    host: &dyn BuiltinHost,
    val: Value,
    msg: &str,
) -> Result<CellId, HostError> {
    let id = val
        .as_cell()
        .ok_or_else(|| HostError::TypeError(msg.to_string()))?;
    let cell = host
        .heap()
        .get(id)
        .ok_or_else(|| HostError::TypeError(msg.to_string()))?;
    match cell.data() {
        HeapCell::Builtin(b) if b.as_any().is::<T>() => Ok(id),
        _ => Err(HostError::TypeError(msg.to_string())),
    }
}

fn with_payload_mut<T: 'static, R>(
    host: &mut dyn BuiltinHost,
    val: Value,
    msg: &str,
    f: impl FnOnce(&mut T) -> R,
) -> Result<R, HostError> {
    let id = payload_ref::<T>(host, val, msg)?;
    let cell = host
        .heap_mut()
        .get_mut(id)
        .ok_or_else(|| HostError::TypeError(msg.to_string()))?;
    if let HeapCell::Builtin(b) = cell.data_mut() {
        if let Some(typed) = b.as_any_mut().downcast_mut::<T>() {
            return Ok(f(typed));
        }
    }
    Err(HostError::TypeError(msg.to_string()))
}

fn map_ctor(host: &mut dyn BuiltinHost, _this: Value, _args: &[Value]) -> Result<Value, HostError> {
    let proto = host.intrinsics().map_proto;
    host.alloc_builtin(Box::new(MapData::default()), proto)
}

fn normalize_map_key(k: Value) -> Value {
    if let Ok(n) = k.as_f64() {
        if n == 0.0 {
            return Value::from_f64(0.0);
        }
    }
    k
}

fn map_set(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let k = normalize_map_key(args.first().copied().unwrap_or(Value::UNDEFINED));
    let v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.set requires a Map")?;
    let existing = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
        map.entries
            .iter()
            .position(|&(ek, _)| same_value_zero(host, ek, k))
    };
    with_payload_mut::<MapData, _>(host, this, "Map", |map| {
        if let Some(idx) = existing {
            map.entries[idx].1 = v;
        } else {
            map.entries.push((k, v));
        }
    })?;
    Ok(this)
}

fn map_get(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.get requires a Map")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
    Ok(map
        .entries
        .iter()
        .find(|&&(ek, _)| same_value_zero(host, ek, k))
        .map_or(Value::UNDEFINED, |&(_, v)| v))
}

fn map_has(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.has requires a Map")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
    Ok(Value::from_bool(
        map.entries
            .iter()
            .any(|&(ek, _)| same_value_zero(host, ek, k)),
    ))
}

fn map_delete(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.delete requires a Map")?;
    let pos = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
        map.entries
            .iter()
            .position(|&(ek, _)| same_value_zero(host, ek, k))
    };
    let deleted = with_payload_mut::<MapData, _>(host, this, "Map", |map| {
        if let Some(i) = pos {
            map.entries.remove(i);
            true
        } else {
            false
        }
    })?;
    Ok(Value::from_bool(deleted))
}

fn map_clear(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    with_payload_mut::<MapData, _>(host, this, "Map.prototype.clear requires a Map", |m| {
        m.entries.clear()
    })?;
    Ok(Value::UNDEFINED)
}

fn map_size(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    let id = payload_ref::<MapData>(host, this, "Map.prototype.size requires a Map")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
    Ok(Value::from_f64(map.entries.len() as f64))
}

fn map_for_each(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "Callback is not a function".to_string(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.forEach requires a Map")?;
    let entries = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<MapData>()
            .expect("MapData")
            .entries
            .clone()
    };
    for (k, v) in entries {
        host.call(cb, this_arg, &[v, k, this])?;
    }
    Ok(Value::UNDEFINED)
}

fn set_ctor(host: &mut dyn BuiltinHost, _this: Value, _args: &[Value]) -> Result<Value, HostError> {
    let proto = host.intrinsics().set_proto;
    host.alloc_builtin(Box::new(SetData::default()), proto)
}

fn set_add(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let val = normalize_map_key(args.first().copied().unwrap_or(Value::UNDEFINED));
    let id = payload_ref::<SetData>(host, this, "Set.prototype.add requires a Set")?;
    let exists = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let set = b.as_any().downcast_ref::<SetData>().expect("SetData");
        set.values.iter().any(|&v| same_value_zero(host, v, val))
    };
    if !exists {
        with_payload_mut::<SetData, _>(host, this, "Set", |s| s.values.push(val))?;
    }
    Ok(this)
}

fn set_has(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<SetData>(host, this, "Set.prototype.has requires a Set")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let set = b.as_any().downcast_ref::<SetData>().expect("SetData");
    Ok(Value::from_bool(
        set.values.iter().any(|&v| same_value_zero(host, v, val)),
    ))
}

fn set_delete(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<SetData>(host, this, "Set.prototype.delete requires a Set")?;
    let pos = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let set = b.as_any().downcast_ref::<SetData>().expect("SetData");
        set.values
            .iter()
            .position(|&v| same_value_zero(host, v, val))
    };
    let deleted = with_payload_mut::<SetData, _>(host, this, "Set", |s| {
        if let Some(i) = pos {
            s.values.remove(i);
            true
        } else {
            false
        }
    })?;
    Ok(Value::from_bool(deleted))
}

fn set_clear(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    with_payload_mut::<SetData, _>(host, this, "Set.prototype.clear requires a Set", |s| {
        s.values.clear()
    })?;
    Ok(Value::UNDEFINED)
}

fn set_size(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    let id = payload_ref::<SetData>(host, this, "Set.prototype.size requires a Set")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let set = b.as_any().downcast_ref::<SetData>().expect("SetData");
    Ok(Value::from_f64(set.values.len() as f64))
}

fn set_for_each(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "Callback is not a function".to_string(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<SetData>(host, this, "Set.prototype.forEach requires a Set")?;
    let values = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        b.as_any()
            .downcast_ref::<SetData>()
            .expect("SetData")
            .values
            .clone()
    };
    for v in values {
        host.call(cb, this_arg, &[v, v, this])?;
    }
    Ok(Value::UNDEFINED)
}

fn require_weak_key(host: &dyn BuiltinHost, key: Value) -> Result<CellId, HostError> {
    if host.is_object(key) || host.is_callable(key) {
        if let Some(id) = key.as_cell() {
            return Ok(id);
        }
    }
    Err(HostError::TypeError(
        "Invalid value used as weak key".to_string(),
    ))
}

fn weakmap_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let proto = host.intrinsics().weakmap_proto;
    host.alloc_builtin(Box::new(WeakMapData::default()), proto)
}

fn weakmap_set(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let key_id = require_weak_key(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let val = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    with_payload_mut::<WeakMapData, _>(
        host,
        this,
        "WeakMap.prototype.set requires a WeakMap",
        |wm| {
            if let Some(entry) = wm.entries.iter_mut().find(|(k, _)| *k == key_id) {
                entry.1 = val;
            } else {
                wm.entries.push((key_id, val));
            }
        },
    )?;
    Ok(this)
}

fn weakmap_get(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let key = args.first().copied().unwrap_or(Value::UNDEFINED);
    let Some(key_id) = key.as_cell() else {
        return Ok(Value::UNDEFINED);
    };
    let id = payload_ref::<WeakMapData>(host, this, "WeakMap.prototype.get requires a WeakMap")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let wm = b
        .as_any()
        .downcast_ref::<WeakMapData>()
        .expect("WeakMapData");
    Ok(wm
        .entries
        .iter()
        .find(|&&(k, _)| k == key_id)
        .map_or(Value::UNDEFINED, |&(_, v)| v))
}

fn weakmap_has(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let key = args.first().copied().unwrap_or(Value::UNDEFINED);
    let Some(key_id) = key.as_cell() else {
        return Ok(Value::FALSE);
    };
    let id = payload_ref::<WeakMapData>(host, this, "WeakMap.prototype.has requires a WeakMap")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let wm = b
        .as_any()
        .downcast_ref::<WeakMapData>()
        .expect("WeakMapData");
    Ok(Value::from_bool(
        wm.entries.iter().any(|&(k, _)| k == key_id),
    ))
}

fn weakmap_delete(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let key = args.first().copied().unwrap_or(Value::UNDEFINED);
    let Some(key_id) = key.as_cell() else {
        return Ok(Value::FALSE);
    };
    let deleted = with_payload_mut::<WeakMapData, _>(host, this, "WeakMap", |wm| {
        if let Some(pos) = wm.entries.iter().position(|&(k, _)| k == key_id) {
            wm.entries.remove(pos);
            true
        } else {
            false
        }
    })?;
    Ok(Value::from_bool(deleted))
}

fn weakset_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let proto = host.intrinsics().weakset_proto;
    host.alloc_builtin(Box::new(WeakSetData::default()), proto)
}

fn weakset_add(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let key_id = require_weak_key(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    with_payload_mut::<WeakSetData, _>(host, this, "WeakSet", |ws| {
        if !ws.values.contains(&key_id) {
            ws.values.push(key_id);
        }
    })?;
    Ok(this)
}

fn weakset_has(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let Some(key_id) = args.first().copied().unwrap_or(Value::UNDEFINED).as_cell() else {
        return Ok(Value::FALSE);
    };
    let id = payload_ref::<WeakSetData>(host, this, "WeakSet")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let ws = b
        .as_any()
        .downcast_ref::<WeakSetData>()
        .expect("WeakSetData");
    Ok(Value::from_bool(ws.values.contains(&key_id)))
}

fn weakset_delete(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let Some(key_id) = args.first().copied().unwrap_or(Value::UNDEFINED).as_cell() else {
        return Ok(Value::FALSE);
    };
    let deleted = with_payload_mut::<WeakSetData, _>(host, this, "WeakSet", |ws| {
        if let Some(pos) = ws.values.iter().position(|&id| id == key_id) {
            ws.values.remove(pos);
            true
        } else {
            false
        }
    })?;
    Ok(Value::from_bool(deleted))
}

fn weakref_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target_id = require_weak_key(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let proto = host.intrinsics().weakref_proto;
    host.alloc_builtin(
        Box::new(WeakRefData {
            target: Some(target_id),
        }),
        proto,
    )
}

fn weakref_deref(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = payload_ref::<WeakRefData>(host, this, "WeakRef.prototype.deref requires a WeakRef")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let wr = b
        .as_any()
        .downcast_ref::<WeakRefData>()
        .expect("WeakRefData");
    match wr.target {
        Some(target_id) if host.heap().is_alive(target_id) => Ok(Value::from_cell(target_id)),
        _ => Ok(Value::UNDEFINED),
    }
}

fn fr_ctor(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "FinalizationRegistry callback must be a function".to_string(),
        ));
    }
    let proto = host.intrinsics().finalization_registry_proto;
    let guard = host.roots().pin(cb);
    let obj = host.alloc_builtin(
        Box::new(FinalizationRegistryData {
            cleanup_callback: cb,
            entries: Vec::new(),
            pending_held: Vec::new(),
        }),
        proto,
    )?;
    drop(guard);
    Ok(obj)
}

fn fr_register(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let target_id = require_weak_key(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let held = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let token = match args.get(2).copied() {
        Some(v) if !v.is_undefined() => Some(require_weak_key(host, v)?),
        _ => None,
    };
    with_payload_mut::<FinalizationRegistryData, _>(host, this, "FinalizationRegistry", |fr| {
        fr.entries.push(FinalizationEntry {
            target: target_id,
            held_value: held,
            unregister_token: token,
        });
    })?;
    Ok(Value::UNDEFINED)
}

fn fr_unregister(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let token_id = require_weak_key(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let removed = with_payload_mut::<FinalizationRegistryData, _>(
        host,
        this,
        "FinalizationRegistry",
        |fr| {
            let before = fr.entries.len();
            fr.entries.retain(|e| e.unregister_token != Some(token_id));
            before != fr.entries.len()
        },
    )?;
    Ok(Value::from_bool(removed))
}

fn fr_cleanup_some(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let (cb, pending) = {
        let id = payload_ref::<FinalizationRegistryData>(host, this, "FinalizationRegistry")?;
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let fr = b
            .as_any()
            .downcast_ref::<FinalizationRegistryData>()
            .expect("FR");
        let custom = args.first().copied().filter(|v| !v.is_undefined());
        if let Some(c) = custom {
            if !host.is_callable(c) {
                return Err(HostError::TypeError(
                    "cleanupSome callback must be a function".to_string(),
                ));
            }
        }
        (
            custom.unwrap_or(fr.cleanup_callback),
            fr.pending_held.clone(),
        )
    };
    with_payload_mut::<FinalizationRegistryData, _>(host, this, "FinalizationRegistry", |fr| {
        fr.pending_held.clear();
    })?;
    let cg = host.roots().pin(cb);
    for held in pending {
        let hg = host.roots().pin(held);
        host.call(cb, Value::UNDEFINED, &[held])?;
        drop(hg);
    }
    drop(cg);
    Ok(Value::UNDEFINED)
}
