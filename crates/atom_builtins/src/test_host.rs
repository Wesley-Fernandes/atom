use std::collections::HashMap;

use atom_gc::{RootGuard, RootSet};
use atom_objects::{
    BuiltinHost, BuiltinIntrinsics, BuiltinPayload, HeapCell, HostError, JsHeap, NativeFn,
    PrimitiveHint, PropertyDescriptor, PropertyKey, ShapeTable, StringInterner, alloc_array,
    alloc_object, alloc_string, array_delete, array_delete_named, array_get, array_get_named,
    array_length, array_named_keys, array_set, array_set_named, concat_strings, object_delete,
    object_get, object_has_own, object_own_keys, object_set, string_units,
};
use atom_value::{CellId, Value};

use crate::helpers::{format_number_js, key};

pub struct TestHost {
    pub roots: RootSet,
    pub heap: JsHeap,
    pub interner: StringInterner,
    pub shapes: ShapeTable,
    pub intrinsics: BuiltinIntrinsics,
    pub global: Value,
    pub natives: Vec<NativeFn>,
    pub native_map: HashMap<CellId, usize>,
    pub builtin_props: HashMap<CellId, Value>,
    pub prints: Vec<String>,
    pub next_sym: u64,
    _pins: Vec<RootGuard>,
}

impl TestHost {
    pub fn new() -> Self {
        let roots = RootSet::new();
        let mut heap = JsHeap::with_roots(roots.clone());
        let interner = StringInterner::new(&roots);
        let _shapes = ShapeTable::new();

        let obj_proto = alloc_object(&mut heap).expect("obj_proto");
        let mut pins = vec![roots.pin(obj_proto)];
        let mut intrinsics = BuiltinIntrinsics {
            object_proto: obj_proto,
            ..Default::default()
        };
        macro_rules! alloc_p {
            ($field:ident) => {
                let p = alloc_object(&mut heap).expect("proto");
                pins.push(roots.pin(p));
                intrinsics.$field = p;
            };
        }
        alloc_p!(function_proto);
        alloc_p!(array_proto);
        alloc_p!(string_proto);
        alloc_p!(number_proto);
        alloc_p!(boolean_proto);
        alloc_p!(symbol_proto);
        alloc_p!(bigint_proto);
        alloc_p!(error_proto);
        alloc_p!(type_error_proto);
        alloc_p!(range_error_proto);
        alloc_p!(reference_error_proto);
        alloc_p!(syntax_error_proto);
        alloc_p!(regexp_proto);
        alloc_p!(date_proto);
        alloc_p!(map_proto);
        alloc_p!(set_proto);
        alloc_p!(weakmap_proto);
        alloc_p!(weakset_proto);
        alloc_p!(weakref_proto);
        alloc_p!(finalization_registry_proto);
        alloc_p!(array_buffer_proto);
        alloc_p!(shared_array_buffer_proto);
        alloc_p!(data_view_proto);
        alloc_p!(promise_proto);
        alloc_p!(generator_proto);

        let mut shapes = ShapeTable::new();
        for sub_err in [
            intrinsics.type_error_proto,
            intrinsics.range_error_proto,
            intrinsics.reference_error_proto,
            intrinsics.syntax_error_proto,
        ] {
            object_set(
                &mut heap,
                &mut shapes,
                sub_err,
                key("\0proto"),
                intrinsics.error_proto,
            )
            .expect("err proto");
        }

        let global = alloc_object(&mut heap).expect("global");
        pins.push(roots.pin(global));

        let mut host = Self {
            roots,
            heap,
            interner,
            shapes,
            intrinsics,
            global,
            natives: Vec::new(),
            native_map: HashMap::new(),
            builtin_props: HashMap::new(),
            prints: Vec::new(),
            next_sym: 1,
            _pins: pins,
        };
        crate::install(&mut host).expect("install builtins");
        host
    }

    pub fn call_global(&mut self, name: &str, args: &[Value]) -> Result<Value, HostError> {
        let f = self.get_property(self.global, &key(name))?;
        self.call(f, Value::UNDEFINED, args)
    }

    pub fn call_method(
        &mut self,
        obj: Value,
        name: &str,
        args: &[Value],
    ) -> Result<Value, HostError> {
        let f = self.get_property(obj, &key(name))?;
        self.call(f, obj, args)
    }
}

impl BuiltinHost for TestHost {
    fn roots(&self) -> &RootSet {
        &self.roots
    }
    fn heap(&self) -> &JsHeap {
        &self.heap
    }
    fn heap_mut(&mut self) -> &mut JsHeap {
        &mut self.heap
    }
    fn shapes_mut(&mut self) -> &mut ShapeTable {
        &mut self.shapes
    }

    fn collect_gc(&mut self) -> usize {
        self.heap.collect().freed
    }

    fn intern_utf8(&mut self, text: &str) -> Result<Value, HostError> {
        let units: Vec<u16> = text.encode_utf16().collect();
        Ok(self.interner.intern_units(&mut self.heap, &units)?)
    }
    fn intern_utf16(&mut self, units: &[u16]) -> Result<Value, HostError> {
        Ok(self.interner.intern_units(&mut self.heap, units)?)
    }
    fn alloc_string(&mut self, units: &[u16]) -> Result<Value, HostError> {
        Ok(alloc_string(&mut self.heap, units)?)
    }
    fn string_units(&self, value: Value) -> Option<Vec<u16>> {
        string_units(&self.heap, value).ok()
    }
    fn concat_strings(&mut self, left: Value, right: Value) -> Result<Value, HostError> {
        Ok(concat_strings(&mut self.heap, left, right)?)
    }

    fn alloc_object(&mut self, proto: Value) -> Result<Value, HostError> {
        let pg = self.roots.pin(proto);
        let obj = alloc_object(&mut self.heap)?;
        let og = self.roots.pin(obj);
        object_set(&mut self.heap, &mut self.shapes, obj, key("\0proto"), proto)?;
        drop(og);
        drop(pg);
        Ok(obj)
    }

    fn alloc_array(&mut self, len: usize) -> Result<Value, HostError> {
        let arr = alloc_array(&mut self.heap)?;
        let ag = self.roots.pin(arr);
        atom_objects::array_set_length(&mut self.heap, arr, len as u32)?;
        let proto = self.intrinsics.array_proto;
        array_set_named(&mut self.heap, &mut self.shapes, arr, key("\0proto"), proto)?;
        drop(ag);
        Ok(arr)
    }

    fn alloc_builtin(
        &mut self,
        payload: Box<dyn BuiltinPayload>,
        proto: Value,
    ) -> Result<Value, HostError> {
        let pg = self.roots.pin(proto);
        let val = self.heap.alloc(HeapCell::Builtin(payload))?;
        let vg = self.roots.pin(val);
        let backing = self.alloc_object(proto)?;
        self._pins.push(self.roots.pin(backing));
        self.builtin_props
            .insert(val.as_cell().expect("cell"), backing);
        drop(vg);
        drop(pg);
        Ok(val)
    }

    fn get_property(&mut self, object: Value, k: &PropertyKey) -> Result<Value, HostError> {
        if let Some(cell) = object.as_cell() {
            match self.heap.get(cell).map(|c| c.data()) {
                Some(HeapCell::Array(_)) => {
                    if k.as_utf16() == "length".encode_utf16().collect::<Vec<u16>>().as_slice() {
                        return Ok(Value::from_f64(f64::from(
                            array_length(&self.heap, object).unwrap_or(0),
                        )));
                    }
                    if let Some(idx) = k.array_index() {
                        if let Some(v) = array_get(&self.heap, object, idx) {
                            return Ok(v);
                        }
                    } else if let Some(v) = array_get_named(&self.heap, &self.shapes, object, k) {
                        return Ok(v);
                    }
                    let proto = self.intrinsics.array_proto;
                    return Ok(
                        object_get(&self.heap, &self.shapes, proto, k).unwrap_or(Value::UNDEFINED)
                    );
                }
                Some(HeapCell::Object(_) | HeapCell::Function(_)) => {
                    let mut cur = object;
                    let mut depth = 0;
                    while depth < 64 {
                        if let Some(v) = object_get(&self.heap, &self.shapes, cur, k) {
                            return Ok(v);
                        }
                        let proto = self.get_prototype(cur);
                        if proto.is_null() || proto.is_undefined() || proto == cur {
                            break;
                        }
                        cur = proto;
                        depth += 1;
                    }
                    return Ok(Value::UNDEFINED);
                }
                Some(HeapCell::String(_)) => {
                    let proto = self.intrinsics.string_proto;
                    return Ok(
                        object_get(&self.heap, &self.shapes, proto, k).unwrap_or(Value::UNDEFINED)
                    );
                }
                Some(HeapCell::Builtin(_)) => {
                    if let Some(&backing) = self.builtin_props.get(&cell) {
                        return self.get_property(backing, k);
                    }
                    return Ok(Value::UNDEFINED);
                }
                _ => {}
            }
        }
        if object.as_f64().is_ok() {
            return Ok(
                object_get(&self.heap, &self.shapes, self.intrinsics.number_proto, k)
                    .unwrap_or(Value::UNDEFINED),
            );
        }
        Ok(Value::UNDEFINED)
    }

    fn set_property(
        &mut self,
        object: Value,
        k: &PropertyKey,
        value: Value,
    ) -> Result<bool, HostError> {
        if let Some(cell) = object.as_cell() {
            match self.heap.get(cell).map(|c| c.data()) {
                Some(HeapCell::Array(_)) => {
                    if let Some(idx) = k.array_index() {
                        array_set(&mut self.heap, object, idx, value)?;
                    } else {
                        array_set_named(
                            &mut self.heap,
                            &mut self.shapes,
                            object,
                            k.clone(),
                            value,
                        )?;
                    }
                    return Ok(true);
                }
                Some(HeapCell::Object(_) | HeapCell::Function(_)) => {
                    object_set(&mut self.heap, &mut self.shapes, object, k.clone(), value)?;
                    return Ok(true);
                }
                Some(HeapCell::Builtin(_)) => {
                    if let Some(&backing) = self.builtin_props.get(&cell) {
                        return self.set_property(backing, k, value);
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    }

    fn has_property(&mut self, object: Value, k: &PropertyKey) -> Result<bool, HostError> {
        if self.has_own_property(object, k) {
            return Ok(true);
        }
        let proto = self.get_prototype(object);
        if !proto.is_null() && !proto.is_undefined() && proto != object {
            return self.has_property(proto, k);
        }
        Ok(false)
    }

    fn has_own_property(&self, object: Value, k: &PropertyKey) -> bool {
        let Some(cell) = object.as_cell() else {
            return false;
        };
        match self.heap.get(cell).map(|c| c.data()) {
            Some(HeapCell::Object(_) | HeapCell::Function(_)) => object_has_own(&self.heap, &self.shapes, object, k),
            Some(HeapCell::Array(_)) => {
                if let Some(idx) = k.array_index() {
                    array_get(&self.heap, object, idx).is_some()
                } else {
                    array_get_named(&self.heap, &self.shapes, object, k).is_some()
                }
            }
            _ => false,
        }
    }

    fn delete_property(&mut self, object: Value, k: &PropertyKey) -> Result<bool, HostError> {
        let Some(cell) = object.as_cell() else {
            return Ok(true);
        };
        match self.heap.get(cell).map(|c| c.data()) {
            Some(HeapCell::Array(_)) => {
                if let Some(idx) = k.array_index() {
                    Ok(array_delete(&mut self.heap, object, idx)?)
                } else {
                    Ok(array_delete_named(
                        &mut self.heap,
                        &mut self.shapes,
                        object,
                        k,
                    )?)
                }
            }
            Some(HeapCell::Object(_) | HeapCell::Function(_)) => {
                Ok(object_delete(&mut self.heap, &mut self.shapes, object, k)?)
            }
            _ => Ok(true),
        }
    }

    fn own_keys(&mut self, object: Value) -> Result<Vec<PropertyKey>, HostError> {
        let Some(cell) = object.as_cell() else {
            return Ok(Vec::new());
        };
        match self.heap.get(cell).map(|c| c.data()) {
            Some(HeapCell::Object(_) | HeapCell::Function(_)) => Ok(object_own_keys(&self.heap, &self.shapes, object)?),
            Some(HeapCell::Array(_)) => {
                let len = array_length(&self.heap, object).unwrap_or(0);
                let mut keys = Vec::new();
                for i in 0..len {
                    if array_get(&self.heap, object, i).is_some() {
                        keys.push(PropertyKey::from_utf8(&i.to_string()));
                    }
                }
                keys.extend(array_named_keys(&self.heap, &self.shapes, object)?);
                Ok(keys)
            }
            _ => Ok(Vec::new()),
        }
    }

    fn define_own_property(
        &mut self,
        object: Value,
        k: &PropertyKey,
        desc: PropertyDescriptor,
    ) -> Result<bool, HostError> {
        if let Some(v) = desc.value {
            self.set_property(object, k, v)?;
        }
        Ok(true)
    }

    fn get_own_property_descriptor(
        &mut self,
        object: Value,
        k: &PropertyKey,
    ) -> Option<PropertyDescriptor> {
        if !self.has_own_property(object, k) {
            return None;
        }
        let val = object_get(&self.heap, &self.shapes, object, k).unwrap_or(Value::UNDEFINED);
        Some(PropertyDescriptor {
            value: Some(val),
            writable: Some(true),
            enumerable: Some(true),
            configurable: Some(true),
            ..Default::default()
        })
    }

    fn get_prototype(&self, object: Value) -> Value {
        object_get(&self.heap, &self.shapes, object, &key("\0proto")).unwrap_or(Value::NULL)
    }

    fn set_prototype(&mut self, object: Value, proto: Value) -> Result<bool, HostError> {
        self.set_property(object, &key("\0proto"), proto)
    }

    fn register_native(
        &mut self,
        name: &str,
        length: u16,
        _is_ctor: bool,
        func: NativeFn,
    ) -> Result<Value, HostError> {
        let obj = self.alloc_object(self.intrinsics.function_proto)?;
        let g = self.roots.pin(obj);
        let idx = self.natives.len();
        self.natives.push(func);
        self.native_map.insert(obj.as_cell().expect("cell"), idx);
        let n = self.intern_utf8(name)?;
        self.set_property(obj, &key("name"), n)?;
        self.set_property(obj, &key("length"), Value::from_i32(i32::from(length)))?;
        drop(g);
        Ok(obj)
    }

    fn call(&mut self, callee: Value, this: Value, args: &[Value]) -> Result<Value, HostError> {
        let cell = callee
            .as_cell()
            .ok_or_else(|| HostError::TypeError("Not callable".to_string()))?;
        let idx = *self
            .native_map
            .get(&cell)
            .ok_or_else(|| HostError::TypeError("Not callable".to_string()))?;
        let f = self.natives[idx];
        f(self, this, args)
    }

    fn construct(
        &mut self,
        callee: Value,
        args: &[Value],
        _new_target: Value,
    ) -> Result<Value, HostError> {
        self.call(callee, Value::UNDEFINED, args)
    }

    fn is_callable(&self, value: Value) -> bool {
        value
            .as_cell()
            .is_some_and(|c| self.native_map.contains_key(&c))
    }

    fn is_constructor(&self, value: Value) -> bool {
        self.is_callable(value)
    }

    fn is_object(&self, value: Value) -> bool {
        value.as_cell().is_some_and(|c| {
            matches!(
                self.heap.get(c).map(|cell| cell.data()),
                Some(
                    HeapCell::Object(_)
                        | HeapCell::Function(_)
                        | HeapCell::Array(_)
                        | HeapCell::Builtin(_)
                )
            )
        })
    }

    fn to_boolean(&self, value: Value) -> bool {
        if value.is_undefined() || value.is_null() {
            return false;
        }
        if let Some(b) = value.as_bool() {
            return b;
        }
        if let Ok(n) = value.as_f64() {
            return n != 0.0 && !n.is_nan();
        }
        if let Some(u) = self.string_units(value) {
            return !u.is_empty();
        }
        true
    }

    fn to_number(&mut self, value: Value) -> Result<f64, HostError> {
        if value.is_undefined() {
            return Ok(f64::NAN);
        }
        if value.is_null() {
            return Ok(0.0);
        }
        if let Some(b) = value.as_bool() {
            return Ok(if b { 1.0 } else { 0.0 });
        }
        if let Ok(n) = value.as_f64() {
            return Ok(n);
        }
        if let Some(u) = self.string_units(value) {
            let s = String::from_utf16_lossy(&u);
            let t = s.trim();
            if t.is_empty() {
                return Ok(0.0);
            }
            return Ok(t.parse::<f64>().unwrap_or(f64::NAN));
        }
        Ok(f64::NAN)
    }

    fn to_string(&mut self, value: Value) -> Result<Value, HostError> {
        if value.is_undefined() {
            return self.intern_utf8("undefined");
        }
        if value.is_null() {
            return self.intern_utf8("null");
        }
        if let Some(b) = value.as_bool() {
            return self.intern_utf8(if b { "true" } else { "false" });
        }
        if let Ok(n) = value.as_f64() {
            return self.intern_utf8(&format_number_js(n));
        }
        if self.string_units(value).is_some() {
            return Ok(value);
        }
        self.intern_utf8("[object Object]")
    }

    fn to_primitive(&mut self, value: Value, _hint: PrimitiveHint) -> Result<Value, HostError> {
        Ok(value)
    }

    fn to_property_key(&mut self, value: Value) -> Result<PropertyKey, HostError> {
        let s = self.to_string(value)?;
        Ok(PropertyKey::from_utf16(
            &self.string_units(s).unwrap_or_default(),
        ))
    }

    fn global_object(&self) -> Value {
        self.global
    }
    fn intrinsics(&self) -> &BuiltinIntrinsics {
        &self.intrinsics
    }
    fn intrinsics_mut(&mut self) -> &mut BuiltinIntrinsics {
        &mut self.intrinsics
    }
    fn enqueue_microtask(&mut self, _job: Value, _args: Vec<Value>) -> Result<(), HostError> {
        Ok(())
    }
    fn print(&mut self, text: &str) {
        self.prints.push(text.to_string());
    }
    fn next_symbol_id(&mut self) -> u64 {
        let id = self.next_sym;
        self.next_sym += 1;
        id
    }
    fn eval_expression(&mut self, _source: &str) -> Result<Value, HostError> {
        Ok(Value::UNDEFINED)
    }
    fn eval_script(&mut self, _source: &str) -> Result<Value, HostError> {
        Ok(Value::UNDEFINED)
    }
}
