use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{
    BuiltinHost, BuiltinIterable, BuiltinPayload, HeapCell, HostError, PropertyKey,
};
use atom_value::{CellId, Value};

use crate::helpers::{key, same_value_zero, set_ctor_prop, set_fn};
use crate::std05_iter::{map_entries, map_keys, map_values, set_entries, set_values};

const EMPTY_SLOT: u32 = u32::MAX;
const INITIAL_BUCKETS: usize = 8;

fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Hash estável para `SameValueZero`: `-0` e `+0` colidem, todos os NaN idem,
/// strings usam o conteúdo e objetos/símbolos usam a identidade da célula.
fn hash_value(host: &dyn BuiltinHost, key: Value) -> u64 {
    if let Some(i) = key.as_int32() {
        return mix64((i as i64 as u64) ^ 0x9E37_79B9_7F4A_7C15);
    }
    if let Ok(n) = key.as_f64() {
        let bits = if n == 0.0 {
            0u64
        } else if n.is_nan() {
            f64::INFINITY.to_bits()
        } else {
            n.to_bits()
        };
        return mix64(bits ^ 0xD1B5_4A32_D192_ED03);
    }
    if let Some(cell) = key.as_cell() {
        let is_string = host
            .heap()
            .get(cell)
            .is_some_and(|c| matches!(c.data(), HeapCell::String(_)));
        if is_string {
            let units = atom_objects::string_units(host.heap(), key).unwrap_or_default();
            let mut h: u64 = 0xCBF2_9CE4_8422_2325;
            for unit in units {
                h = (h ^ u64::from(unit)).wrapping_mul(0x0000_0100_0000_01B3);
            }
            return mix64(h);
        }
        return mix64((cell.get() as u64) ^ 0x517C_C1B7_2722_0A95);
    }
    mix64(key.to_bits())
}

/// Tabela hash com ordem de inserção (desenho inspirado no `OrderedHashTable`
/// do V8): buckets encadeados mais uma lista de entradas em ordem.
///
/// Entradas removidas viram buracos (`None`) e são compactadas quando a
/// proporção de buracos cresce.
#[derive(Debug)]
pub struct OrderedHashTable<V> {
    entries: Vec<Option<(Value, V)>>,
    hashes: Vec<u64>,
    chain: Vec<u32>,
    buckets: Vec<u32>,
    live: usize,
}

impl<V: Copy> Default for OrderedHashTable<V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            hashes: Vec::new(),
            chain: Vec::new(),
            buckets: Vec::new(),
            live: 0,
        }
    }
}

impl<V: Copy> OrderedHashTable<V> {
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    fn bucket_of(hash: u64, bucket_count: usize) -> usize {
        (hash as usize) & (bucket_count - 1)
    }

    pub fn find_index<E: Fn(&Value, &Value) -> bool>(
        &self,
        hash: u64,
        key: &Value,
        eq: E,
    ) -> Option<usize> {
        if self.buckets.is_empty() {
            return None;
        }
        let mut idx = self.buckets[Self::bucket_of(hash, self.buckets.len())];
        while idx != EMPTY_SLOT {
            let i = idx as usize;
            if let Some((existing, _)) = &self.entries[i]
                && self.hashes[i] == hash
                && eq(existing, key)
            {
                return Some(i);
            }
            idx = self.chain[i];
        }
        None
    }

    pub fn get<E: Fn(&Value, &Value) -> bool>(&self, hash: u64, key: &Value, eq: E) -> Option<V> {
        self.find_index(hash, key, eq)
            .and_then(|i| self.entries[i].map(|(_, value)| value))
    }

    pub fn contains<E: Fn(&Value, &Value) -> bool>(&self, hash: u64, key: &Value, eq: E) -> bool {
        self.find_index(hash, key, eq).is_some()
    }

    pub fn set_value_at(&mut self, index: usize, value: V) {
        if let Some((_, slot)) = &mut self.entries[index] {
            *slot = value;
        }
    }

    /// Insere uma chave ausente (o chamador já verificou com `find_index`).
    pub fn push_new(&mut self, hash: u64, key: Value, value: V) {
        if self.buckets.is_empty() {
            self.buckets = vec![EMPTY_SLOT; INITIAL_BUCKETS];
        }
        if self.entries.len() >= self.buckets.len() * 2 {
            if self.live * 4 < self.entries.len() {
                let buckets = (self.live * 2).next_power_of_two().max(INITIAL_BUCKETS);
                self.compact(buckets);
            } else {
                let buckets = self.buckets.len() * 2;
                self.rehash(buckets);
            }
        }
        let i = self.entries.len();
        let bucket = Self::bucket_of(hash, self.buckets.len());
        self.entries.push(Some((key, value)));
        self.hashes.push(hash);
        self.chain.push(self.buckets[bucket]);
        self.buckets[bucket] = i as u32;
        self.live += 1;
    }

    pub fn remove_at(&mut self, index: usize) -> bool {
        if self.entries[index].is_none() {
            return false;
        }
        let bucket = Self::bucket_of(self.hashes[index], self.buckets.len());
        let mut prev = EMPTY_SLOT;
        let mut cur = self.buckets[bucket];
        while cur != EMPTY_SLOT {
            let cur_index = cur as usize;
            if cur_index == index {
                if prev == EMPTY_SLOT {
                    self.buckets[bucket] = self.chain[cur_index];
                } else {
                    self.chain[prev as usize] = self.chain[cur_index];
                }
                break;
            }
            prev = cur;
            cur = self.chain[cur_index];
        }
        self.entries[index] = None;
        self.live -= 1;
        if self.entries.len() > 32 && self.live * 2 < self.entries.len() {
            let buckets = self.buckets.len().max(INITIAL_BUCKETS);
            self.compact(buckets);
        }
        true
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.hashes.clear();
        self.chain.clear();
        self.buckets.clear();
        self.live = 0;
    }

    fn rehash(&mut self, buckets: usize) {
        let count = buckets.next_power_of_two().max(INITIAL_BUCKETS);
        self.buckets.clear();
        self.buckets.resize(count, EMPTY_SLOT);
        for i in 0..self.entries.len() {
            if self.entries[i].is_some() {
                let bucket = Self::bucket_of(self.hashes[i], count);
                self.chain[i] = self.buckets[bucket];
                self.buckets[bucket] = i as u32;
            } else {
                self.chain[i] = EMPTY_SLOT;
            }
        }
    }

    fn compact(&mut self, buckets: usize) {
        let mut entries = Vec::with_capacity(self.live);
        let mut hashes = Vec::with_capacity(self.live);
        for i in 0..self.entries.len() {
            if let Some(entry) = self.entries[i].take() {
                entries.push(Some(entry));
                hashes.push(self.hashes[i]);
            }
        }
        self.entries = entries;
        self.hashes = hashes;
        self.chain = vec![EMPTY_SLOT; self.entries.len()];
        self.rehash(buckets);
    }

    pub fn for_each<F: FnMut(&Value, &V)>(&self, mut f: F) {
        for (key, value) in self.entries.iter().flatten() {
            f(key, value);
        }
    }

    pub fn entries_vec(&self) -> Vec<(Value, V)> {
        let mut out = Vec::with_capacity(self.live);
        self.for_each(|key, value| out.push((*key, *value)));
        out
    }

    pub fn keys_vec(&self) -> Vec<Value> {
        let mut out = Vec::with_capacity(self.live);
        self.for_each(|key, _| out.push(*key));
        out
    }

    pub fn values_vec(&self) -> Vec<V> {
        let mut out = Vec::with_capacity(self.live);
        self.for_each(|_, value| out.push(*value));
        out
    }
}

#[derive(Debug, Default)]
pub struct MapData {
    pub table: OrderedHashTable<Value>,
}

impl BuiltinPayload for MapData {
    fn trace(&self, tracer: &mut Tracer) {
        self.table.for_each(|key, value| {
            tracer.mark_value(*key);
            tracer.mark_value(*value);
        });
    }
    fn iterable_snapshot(&self) -> Option<BuiltinIterable> {
        Some(BuiltinIterable::Entries(self.table.entries_vec()))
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
    pub table: OrderedHashTable<()>,
}

impl BuiltinPayload for SetData {
    fn trace(&self, tracer: &mut Tracer) {
        self.table.for_each(|key, _| tracer.mark_value(*key));
    }
    fn iterable_snapshot(&self) -> Option<BuiltinIterable> {
        Some(BuiltinIterable::Values(self.table.keys_vec()))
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
    set_fn(host, map_proto, "keys", 0, map_keys)?;
    set_fn(host, map_proto, "values", 0, map_values)?;
    set_fn(host, map_proto, "entries", 0, map_entries)?;
    set_fn(host, map_proto, "Symbol(Symbol.iterator)", 0, map_entries)?;
    let _ = set_ctor_prop(host, global, "Map", 0, map_ctor, map_proto)?;

    let set_proto = host.intrinsics().set_proto;
    set_fn(host, set_proto, "add", 1, set_add)?;
    set_fn(host, set_proto, "has", 1, set_has)?;
    set_fn(host, set_proto, "delete", 1, set_delete)?;
    set_fn(host, set_proto, "clear", 0, set_clear)?;
    set_fn(host, set_proto, "forEach", 1, set_for_each)?;
    set_fn(host, set_proto, "size", 0, set_size)?;
    set_fn(host, set_proto, "keys", 0, set_values)?;
    set_fn(host, set_proto, "values", 0, set_values)?;
    set_fn(host, set_proto, "entries", 0, set_entries)?;
    set_fn(host, set_proto, "Symbol(Symbol.iterator)", 0, set_values)?;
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

pub(crate) fn payload_ref<T: 'static>(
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

fn for_each_iterable_value(
    host: &mut dyn BuiltinHost,
    iterable: Value,
    mut visit: impl FnMut(&mut dyn BuiltinHost, Value) -> Result<(), HostError>,
) -> Result<(), HostError> {
    if iterable.is_undefined() || iterable.is_null() {
        return Ok(());
    }

    let iterable_guard = host.roots().pin(iterable);
    let iterator_method = host.get_property(iterable, &key("Symbol(Symbol.iterator)"))?;
    if !host.is_callable(iterator_method) {
        return Err(HostError::TypeError("Value is not iterable".to_string()));
    }
    let iterator_method_guard = host.roots().pin(iterator_method);
    let iterator = host.call(iterator_method, iterable, &[])?;
    let iterator_guard = host.roots().pin(iterator);
    if !host.is_object(iterator) && !host.is_callable(iterator) {
        return Err(HostError::TypeError(
            "Iterator is not an object".to_string(),
        ));
    }

    loop {
        let next_method = host.get_property(iterator, &key("next"))?;
        if !host.is_callable(next_method) {
            return Err(HostError::TypeError(
                "Iterator next is not a function".to_string(),
            ));
        }
        let next_method_guard = host.roots().pin(next_method);
        let step = host.call(next_method, iterator, &[])?;
        let step_guard = host.roots().pin(step);
        if !host.is_object(step) && !host.is_callable(step) {
            return Err(HostError::TypeError(
                "Iterator result is not an object".to_string(),
            ));
        }
        let done = host.get_property(step, &key("done"))?;
        if host.to_boolean(done) {
            drop(step_guard);
            drop(next_method_guard);
            break;
        }

        let value = host.get_property(step, &key("value"))?;
        let value_guard = host.roots().pin(value);
        visit(host, value)?;
        drop(value_guard);
        drop(step_guard);
        drop(next_method_guard);
    }

    drop(iterator_guard);
    drop(iterator_method_guard);
    drop(iterable_guard);
    Ok(())
}

fn map_ctor(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let proto = host.intrinsics().map_proto;
    let map = host.alloc_builtin(Box::new(MapData::default()), proto)?;
    let map_guard = host.roots().pin(map);
    let iterable = args.first().copied().unwrap_or(Value::UNDEFINED);
    for_each_iterable_value(host, iterable, |host, entry| {
        if !host.is_object(entry) && !host.is_callable(entry) {
            return Err(HostError::TypeError(
                "Iterator value is not an entry object".to_string(),
            ));
        }
        let entry_guard = host.roots().pin(entry);
        let map_key = host.get_property(entry, &PropertyKey::from_utf8("0"))?;
        let key_guard = host.roots().pin(map_key);
        let value = host.get_property(entry, &PropertyKey::from_utf8("1"))?;
        let value_guard = host.roots().pin(value);
        map_set(host, map, &[map_key, value])?;
        drop(value_guard);
        drop(key_guard);
        drop(entry_guard);
        Ok(())
    })?;
    drop(map_guard);
    Ok(map)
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
    let hash = hash_value(host, k);
    let existing = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
        map.table
            .find_index(hash, &k, |a, b| same_value_zero(host, *a, *b))
    };
    with_payload_mut::<MapData, _>(host, this, "Map", |map| {
        if let Some(idx) = existing {
            map.table.set_value_at(idx, v);
        } else {
            map.table.push_new(hash, k, v);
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
    let hash = hash_value(host, k);
    Ok(map
        .table
        .get(hash, &k, |a, b| same_value_zero(host, *a, *b))
        .unwrap_or(Value::UNDEFINED))
}

fn map_has(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.has requires a Map")?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
    let hash = hash_value(host, k);
    Ok(Value::from_bool(
        map.table
            .contains(hash, &k, |a, b| same_value_zero(host, *a, *b)),
    ))
}

fn map_delete(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<MapData>(host, this, "Map.prototype.delete requires a Map")?;
    let hash = hash_value(host, k);
    let pos = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let map = b.as_any().downcast_ref::<MapData>().expect("MapData");
        map.table
            .find_index(hash, &k, |a, b| same_value_zero(host, *a, *b))
    };
    let deleted = with_payload_mut::<MapData, _>(host, this, "Map", |map| {
        pos.is_some_and(|i| map.table.remove_at(i))
    })?;
    Ok(Value::from_bool(deleted))
}

fn map_clear(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    with_payload_mut::<MapData, _>(host, this, "Map.prototype.clear requires a Map", |m| {
        m.table.clear()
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
    Ok(Value::from_f64(map.table.len() as f64))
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
            .table
            .entries_vec()
    };
    for (k, v) in entries {
        host.call(cb, this_arg, &[v, k, this])?;
    }
    Ok(Value::UNDEFINED)
}

fn set_ctor(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let proto = host.intrinsics().set_proto;
    let set = host.alloc_builtin(Box::new(SetData::default()), proto)?;
    let set_guard = host.roots().pin(set);
    let iterable = args.first().copied().unwrap_or(Value::UNDEFINED);
    for_each_iterable_value(host, iterable, |host, value| {
        set_add(host, set, &[value])?;
        Ok(())
    })?;
    drop(set_guard);
    Ok(set)
}

fn set_add(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let val = normalize_map_key(args.first().copied().unwrap_or(Value::UNDEFINED));
    let id = payload_ref::<SetData>(host, this, "Set.prototype.add requires a Set")?;
    let hash = hash_value(host, val);
    let exists = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let set = b.as_any().downcast_ref::<SetData>().expect("SetData");
        set.table
            .contains(hash, &val, |a, b| same_value_zero(host, *a, *b))
    };
    if !exists {
        with_payload_mut::<SetData, _>(host, this, "Set", |s| s.table.push_new(hash, val, ()))?;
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
    let hash = hash_value(host, val);
    Ok(Value::from_bool(set.table.contains(hash, &val, |a, b| {
        same_value_zero(host, *a, *b)
    })))
}

fn set_delete(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let id = payload_ref::<SetData>(host, this, "Set.prototype.delete requires a Set")?;
    let hash = hash_value(host, val);
    let pos = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let set = b.as_any().downcast_ref::<SetData>().expect("SetData");
        set.table
            .find_index(hash, &val, |a, b| same_value_zero(host, *a, *b))
    };
    let deleted = with_payload_mut::<SetData, _>(host, this, "Set", |s| {
        pos.is_some_and(|i| s.table.remove_at(i))
    })?;
    Ok(Value::from_bool(deleted))
}

fn set_clear(host: &mut dyn BuiltinHost, this: Value, _args: &[Value]) -> Result<Value, HostError> {
    with_payload_mut::<SetData, _>(host, this, "Set.prototype.clear requires a Set", |s| {
        s.table.clear()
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
    Ok(Value::from_f64(set.table.len() as f64))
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
            .table
            .keys_vec()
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
