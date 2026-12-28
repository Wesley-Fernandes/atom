use atom_objects::{BuiltinHost, HostError, PropertyKey};
use atom_value::Value;

use crate::helpers::{key, value_to_utf8};
use crate::test_host::TestHost;

fn test_iterator_next(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let items = host.get_property(this, &key("\0test_values"))?;
    let index = host
        .get_property(this, &key("\0test_index"))?
        .as_int32()
        .unwrap_or(0)
        .max(0) as usize;
    let length = host
        .get_property(items, &key("length"))?
        .as_int32()
        .unwrap_or(0)
        .max(0) as usize;
    let result = host.alloc_object(host.intrinsics().object_proto)?;
    let result_guard = host.roots().pin(result);
    if index >= length {
        host.set_property(result, &key("value"), Value::UNDEFINED)?;
        host.set_property(result, &key("done"), Value::TRUE)?;
    } else {
        let value = host.get_property(items, &key(&index.to_string()))?;
        let value_guard = host.roots().pin(value);
        host.set_property(
            this,
            &key("\0test_index"),
            Value::from_i32((index + 1) as i32),
        )?;
        host.set_property(result, &key("value"), value)?;
        host.set_property(result, &key("done"), Value::FALSE)?;
        drop(value_guard);
    }
    drop(result_guard);
    Ok(result)
}

fn test_iterable(host: &mut TestHost, values: &[Value]) -> Value {
    let iterable = host.alloc_object(host.intrinsics.object_proto).unwrap();
    let iterable_guard = host.roots().pin(iterable);
    let items = host.alloc_array(values.len()).unwrap();
    let items_guard = host.roots().pin(items);
    for (index, &value) in values.iter().enumerate() {
        host.set_property(items, &key(&index.to_string()), value)
            .unwrap();
    }
    host.set_property(iterable, &key("\0test_values"), items)
        .unwrap();
    host.set_property(iterable, &key("\0test_index"), Value::from_i32(0))
        .unwrap();
    let iterator_method = host
        .register_native("testIterator", 0, false, |_host, this, _args| Ok(this))
        .unwrap();
    let iterator_method_guard = host.roots().pin(iterator_method);
    let next_method = host
        .register_native("testIteratorNext", 0, false, test_iterator_next)
        .unwrap();
    let next_method_guard = host.roots().pin(next_method);
    host.set_property(iterable, &key("Symbol(Symbol.iterator)"), iterator_method)
        .unwrap();
    host.set_property(iterable, &key("next"), next_method)
        .unwrap();
    drop(next_method_guard);
    drop(iterator_method_guard);
    drop(items_guard);
    drop(iterable_guard);
    iterable
}

#[test]
fn std01_globals_object_error_symbol() {
    let mut h = TestHost::new();
    let global = h.global_object();
    assert_eq!(h.get_property(global, &key("globalThis")).unwrap(), global);
    assert!(
        h.get_property(global, &key("NaN"))
            .unwrap()
            .as_f64()
            .unwrap()
            .is_nan()
    );

    let msg = h.intern_utf8("ola").unwrap();
    h.call_global("print", &[msg, Value::from_i32(42)]).unwrap();
    assert_eq!(h.prints, vec!["ola 42"]);

    // Object.assign + Object.keys
    let target = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let src = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let _g = (h.roots().pin(target), h.roots().pin(src));
    h.set_property(src, &key("a"), Value::from_i32(10)).unwrap();
    h.set_property(src, &key("b"), Value::from_i32(20)).unwrap();
    let obj_ctor = h.get_property(global, &key("Object")).unwrap();
    h.call_method(obj_ctor, "assign", &[target, src]).unwrap();
    assert_eq!(
        h.get_property(target, &key("a")).unwrap().as_f64().unwrap(),
        10.0
    );
    let keys = h.call_method(obj_ctor, "keys", &[target]).unwrap();
    assert_eq!(
        h.get_property(keys, &key("length"))
            .unwrap()
            .as_f64()
            .unwrap(),
        2.0
    );

    // Object.is
    assert_eq!(
        h.call_method(
            obj_ctor,
            "is",
            &[Value::from_f64(f64::NAN), Value::from_f64(f64::NAN)]
        )
        .unwrap(),
        Value::TRUE
    );
    assert_eq!(
        h.call_method(
            obj_ctor,
            "is",
            &[Value::from_f64(0.0), Value::from_f64(-0.0)]
        )
        .unwrap(),
        Value::FALSE
    );

    // Symbol.for / keyFor
    let sym_ctor = h.get_property(global, &key("Symbol")).unwrap();
    let sk = h.intern_utf8("shared").unwrap();
    let s1 = h.call_method(sym_ctor, "for", &[sk]).unwrap();
    let s2 = h.call_method(sym_ctor, "for", &[sk]).unwrap();
    assert_eq!(s1, s2);
    let kf = h.call_method(sym_ctor, "keyFor", &[s1]).unwrap();
    assert_eq!(value_to_utf8(&mut h, kf).unwrap(), "shared");

    // Error
    let bad_s = h.intern_utf8("bad").unwrap();
    let err = h.call_global("TypeError", &[bad_s]).unwrap();
    let err_str = h.call_method(err, "toString", &[]).unwrap();
    assert_eq!(value_to_utf8(&mut h, err_str).unwrap(), "TypeError: bad");
}

#[test]
fn std02_number_math_bigint() {
    let mut h = TestHost::new();
    let global = h.global_object();
    let num_ctor = h.get_property(global, &key("Number")).unwrap();
    assert_eq!(
        h.call_method(num_ctor, "isFinite", &[Value::from_f64(42.0)])
            .unwrap(),
        Value::TRUE
    );
    assert_eq!(
        h.call_method(
            num_ctor,
            "isSafeInteger",
            &[Value::from_f64(9_007_199_254_740_991.0)]
        )
        .unwrap(),
        Value::TRUE
    );
    assert_eq!(
        h.call_method(
            num_ctor,
            "isSafeInteger",
            &[Value::from_f64(9_007_199_254_740_992.0)]
        )
        .unwrap(),
        Value::FALSE
    );

    let s = h
        .call_method(Value::from_i32(255), "toString", &[Value::from_i32(16)])
        .unwrap();
    assert_eq!(value_to_utf8(&mut h, s).unwrap(), "ff");

    let math = h.get_property(global, &key("Math")).unwrap();
    assert_eq!(
        h.call_method(math, "imul", &[Value::from_i32(-1), Value::from_i32(5)])
            .unwrap()
            .as_f64()
            .unwrap(),
        -5.0
    );
    assert_eq!(
        h.call_method(math, "clz32", &[Value::from_i32(1)])
            .unwrap()
            .as_f64()
            .unwrap(),
        31.0
    );
    let hyp = h
        .call_method(math, "hypot", &[Value::from_i32(3), Value::from_i32(4)])
        .unwrap();
    assert_eq!(hyp.as_f64().unwrap(), 5.0);

    let bi_ctor = h.get_property(global, &key("BigInt")).unwrap();
    let bi_str = h.intern_utf8("123456789012345678901234567890").unwrap();
    let bi = h.call(bi_ctor, Value::UNDEFINED, &[bi_str]).unwrap();
    let _g = h.roots().pin(bi);
    let masked = h
        .call_method(bi_ctor, "asUintN", &[Value::from_i32(8), bi])
        .unwrap();
    let out = crate::std02_number_math_bigint::value_to_bigint(&h, masked).unwrap();
    assert_eq!(out.to_string(), "210");
}

#[test]
fn std03_string_utf16_and_surrogates() {
    let mut h = TestHost::new();
    let global = h.global_object();
    let str_ctor = h.get_property(global, &key("String")).unwrap();

    // Surrogate pair U+1F600 (0xD83D, 0xDE00) + lone surrogate 0xD800
    let s = h
        .call_method(
            str_ctor,
            "fromCharCode",
            &[
                Value::from_i32(0xD83D),
                Value::from_i32(0xDE00),
                Value::from_i32(0xD800),
            ],
        )
        .unwrap();
    let _g = h.roots().pin(s);

    assert_eq!(h.call_method(s, "isWellFormed", &[]).unwrap(), Value::FALSE);
    let wf = h.call_method(s, "toWellFormed", &[]).unwrap();
    assert_eq!(h.call_method(wf, "isWellFormed", &[]).unwrap(), Value::TRUE);

    let cp0 = h
        .call_method(s, "codePointAt", &[Value::from_i32(0)])
        .unwrap()
        .as_f64()
        .unwrap();
    assert_eq!(cp0, 0x1F600 as f64);

    let text = h.intern_utf8("  hello world  ").unwrap();
    let _tg = h.roots().pin(text);
    let trimmed = h.call_method(text, "trim", &[]).unwrap();
    let _trg = h.roots().pin(trimmed);
    assert_eq!(value_to_utf8(&mut h, trimmed).unwrap(), "hello world");
    let zero_s = h.intern_utf8("0").unwrap();
    let _zg = h.roots().pin(zero_s);
    let padded = h
        .call_method(trimmed, "padStart", &[Value::from_i32(13), zero_s])
        .unwrap();
    assert_eq!(value_to_utf8(&mut h, padded).unwrap(), "00hello world");
}

#[test]
fn std04_array_and_stable_sort() {
    let mut h = TestHost::new();
    let arr = h.alloc_array(0).unwrap();
    let _g = h.roots().pin(arr);
    h.call_method(
        arr,
        "push",
        &[Value::from_i32(10), Value::from_i32(2), Value::from_i32(1)],
    )
    .unwrap();
    h.call_method(arr, "sort", &[]).unwrap();
    let comma = h.intern_utf8(",").unwrap();
    let joined = h.call_method(arr, "join", &[comma]).unwrap();
    assert_eq!(value_to_utf8(&mut h, joined).unwrap(), "1,10,2");

    // Estabilidade de sort com objetos {k, v}
    let items = h.alloc_array(3).unwrap();
    let _ig = h.roots().pin(items);
    for (idx, (k_val, tag)) in [(1, "a"), (1, "b"), (0, "c")].into_iter().enumerate() {
        let o = h.alloc_object(h.intrinsics.object_proto).unwrap();
        let _og = h.roots().pin(o);
        h.set_property(o, &key("k"), Value::from_i32(k_val))
            .unwrap();
        let tv = h.intern_utf8(tag).unwrap();
        h.set_property(o, &key("t"), tv).unwrap();
        h.set_property(items, &PropertyKey::from_utf8(&idx.to_string()), o)
            .unwrap();
    }
    let cmp = h
        .register_native("cmp", 2, false, |host, _this, args| {
            let ka = host.get_property(args[0], &key("k"))?.as_f64().unwrap();
            let kb = host.get_property(args[1], &key("k"))?.as_f64().unwrap();
            Ok(Value::from_f64(ka - kb))
        })
        .unwrap();
    h.call_method(items, "sort", &[cmp]).unwrap();
    let i0 = h.get_property(items, &key("0")).unwrap();
    let i1 = h.get_property(items, &key("1")).unwrap();
    let i2 = h.get_property(items, &key("2")).unwrap();
    let t0 = h.get_property(i0, &key("t")).unwrap();
    let t1 = h.get_property(i1, &key("t")).unwrap();
    let t2 = h.get_property(i2, &key("t")).unwrap();
    assert_eq!(value_to_utf8(&mut h, t0).unwrap(), "c");
    assert_eq!(value_to_utf8(&mut h, t1).unwrap(), "a");
    assert_eq!(value_to_utf8(&mut h, t2).unwrap(), "b");
}

#[test]
fn std05_collections_and_ephemeron_gc_stress() {
    let mut h = TestHost::new();
    h.heap.set_stress(true);

    let set_iterable = test_iterable(&mut h, &[Value::from_i32(1), Value::from_i32(2)]);
    let _set_iterable_guard = h.roots().pin(set_iterable);
    let set = h.call_global("Set", &[set_iterable]).unwrap();
    let _set_guard = h.roots().pin(set);
    assert_eq!(
        h.call_method(set, "size", &[]).unwrap().as_f64().unwrap(),
        2.0
    );

    let pair = h.alloc_array(2).unwrap();
    let _pair_guard = h.roots().pin(pair);
    h.set_property(pair, &key("0"), Value::from_i32(7)).unwrap();
    h.set_property(pair, &key("1"), Value::from_i32(8)).unwrap();
    let entries = test_iterable(&mut h, &[pair]);
    let _entries_guard = h.roots().pin(entries);
    let initialized_map = h.call_global("Map", &[entries]).unwrap();
    let _initialized_map_guard = h.roots().pin(initialized_map);
    assert_eq!(
        h.call_method(initialized_map, "get", &[Value::from_i32(7)])
            .unwrap()
            .as_f64()
            .unwrap(),
        8.0
    );

    let map = h.call_global("Map", &[]).unwrap();
    let _mg = h.roots().pin(map);
    let k = h.intern_utf8("x").unwrap();
    h.call_method(map, "set", &[k, Value::from_i32(99)])
        .unwrap();
    assert_eq!(
        h.call_method(map, "get", &[k]).unwrap().as_f64().unwrap(),
        99.0
    );

    // Ephemeron: WeakMap com chave viva mantém valor vivo, chave morta libera ambos
    let wm = h.call_global("WeakMap", &[]).unwrap();
    let _wmg = h.roots().pin(wm);
    let dead_key = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let dk_guard = h.roots().pin(dead_key);
    let dead_val = h.alloc_object(h.intrinsics.object_proto).unwrap();
    h.call_method(wm, "set", &[dead_key, dead_val]).unwrap();
    let wr = h.call_global("WeakRef", &[dead_key]).unwrap();
    let _wrg = h.roots().pin(wr);

    assert!(h.call_method(wr, "deref", &[]).unwrap() == dead_key);
    drop(dk_guard);
    h.collect_gc();
    assert!(h.call_method(wr, "deref", &[]).unwrap().is_undefined());
    assert_eq!(h.call_method(wm, "has", &[dead_key]).unwrap(), Value::FALSE);
}

#[test]
fn std06_regexp_flags_and_named_groups() {
    let mut h = TestHost::new();
    let pat = h.intern_utf8("(?<year>\\d{4})-(?<month>\\d{2})").unwrap();
    let _pg = h.roots().pin(pat);
    let flags = h.intern_utf8("g").unwrap();
    let _fg = h.roots().pin(flags);
    let re = h.call_global("RegExp", &[pat, flags]).unwrap();
    let _g = h.roots().pin(re);
    let input = h.intern_utf8("date: 2026-12 and 2027-01").unwrap();
    let _ig = h.roots().pin(input);

    let m1 = h.call_method(re, "exec", &[input]).unwrap();
    let _m1g = h.roots().pin(m1);
    let m1_0 = h.get_property(m1, &key("0")).unwrap();
    assert_eq!(value_to_utf8(&mut h, m1_0).unwrap(), "2026-12");
    let groups = h.get_property(m1, &key("groups")).unwrap();
    let gy = h.get_property(groups, &key("year")).unwrap();
    assert_eq!(value_to_utf8(&mut h, gy).unwrap(), "2026");

    let m2 = h.call_method(re, "exec", &[input]).unwrap();
    let m2_0 = h.get_property(m2, &key("0")).unwrap();
    assert_eq!(value_to_utf8(&mut h, m2_0).unwrap(), "2027-01");

    let class_pattern = h.intern_utf8(r"[\x23-\x5b\x5d-\x7e]").unwrap();
    let _cpg = h.roots().pin(class_pattern);
    let class_re = h.call_global("RegExp", &[class_pattern]).unwrap();
    let _crg = h.roots().pin(class_re);
    for (sample, expected) in [
        ("#", true),
        ("[", true),
        ("]", true),
        ("~", true),
        (" ", false),
    ] {
        let sample = h.intern_utf8(sample).unwrap();
        let _sg = h.roots().pin(sample);
        assert_eq!(
            h.call_method(class_re, "test", &[sample]).unwrap(),
            if expected { Value::TRUE } else { Value::FALSE }
        );
    }

    let unicode_pattern = h.intern_utf8(r"[\u0023-\u005b]").unwrap();
    let _upg = h.roots().pin(unicode_pattern);
    let unicode_re = h.call_global("RegExp", &[unicode_pattern]).unwrap();
    let _urg = h.roots().pin(unicode_re);
    let unicode_sample = h.intern_utf8("[").unwrap();
    let _usg = h.roots().pin(unicode_sample);
    assert_eq!(
        h.call_method(unicode_re, "test", &[unicode_sample])
            .unwrap(),
        Value::TRUE
    );

    let code_point_pattern = h.intern_utf8(r"[\u{0023}-\u{005b}]").unwrap();
    let _cppg = h.roots().pin(code_point_pattern);
    let unicode_flag = h.intern_utf8("u").unwrap();
    let _ufg = h.roots().pin(unicode_flag);
    let code_point_re = h
        .call_global("RegExp", &[code_point_pattern, unicode_flag])
        .unwrap();
    let _cprg = h.roots().pin(code_point_re);
    assert_eq!(
        h.call_method(code_point_re, "test", &[unicode_sample])
            .unwrap(),
        Value::TRUE
    );

    let control_pattern = h.intern_utf8(r"[\0-\x20]").unwrap();
    let _cpg = h.roots().pin(control_pattern);
    let control_re = h.call_global("RegExp", &[control_pattern]).unwrap();
    let _crg = h.roots().pin(control_re);
    let control_sample = h.intern_utf8(" ").unwrap();
    let _csg = h.roots().pin(control_sample);
    assert_eq!(
        h.call_method(control_re, "test", &[control_sample])
            .unwrap(),
        Value::TRUE
    );
}

#[test]
fn std07_json_parse_and_stringify() {
    let mut h = TestHost::new();
    let json = h.get_property(h.global_object(), &key("JSON")).unwrap();
    let raw = h.intern_utf8(r#"{"a":1,"b":[true,null,"hi"]}"#).unwrap();
    let parsed = h.call_method(json, "parse", &[raw]).unwrap();
    let _pg = h.roots().pin(parsed);
    let back = h.call_method(json, "stringify", &[parsed]).unwrap();
    assert_eq!(
        value_to_utf8(&mut h, back).unwrap(),
        r#"{"a":1,"b":[true,null,"hi"]}"#
    );

    // Detecção de ciclo
    let cyc = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let _cg = h.roots().pin(cyc);
    h.set_property(cyc, &key("self"), cyc).unwrap();
    assert!(matches!(
        h.call_method(json, "stringify", &[cyc]),
        Err(HostError::TypeError(_))
    ));
}

#[test]
fn std08_date_and_temporal() {
    let mut h = TestHost::new();
    let iso_in = h.intern_utf8("2026-12-25T15:30:00Z").unwrap();
    let d = h.call_global("Date", &[iso_in]).unwrap();
    let _dg = h.roots().pin(d);
    let iso_out = h.call_method(d, "toISOString", &[]).unwrap();
    assert_eq!(
        value_to_utf8(&mut h, iso_out).unwrap(),
        "2026-12-25T15:30:00.000Z"
    );

    let temporal = h.get_property(h.global_object(), &key("Temporal")).unwrap();
    let pd_ctor = h.get_property(temporal, &key("PlainDate")).unwrap();
    let pd = h
        .call(
            pd_ctor,
            Value::UNDEFINED,
            &[
                Value::from_i32(2026),
                Value::from_i32(12),
                Value::from_i32(25),
            ],
        )
        .unwrap();
    let pd_str = h.call_method(pd, "toString", &[]).unwrap();
    assert_eq!(value_to_utf8(&mut h, pd_str).unwrap(), "2026-12-25");
}

#[test]
fn std09_buffers_typed_arrays_dataview_atomics() {
    let mut h = TestHost::new();
    let opts = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let _og = h.roots().pin(opts);
    h.set_property(opts, &key("maxByteLength"), Value::from_i32(16))
        .unwrap();
    let ab = h
        .call_global("ArrayBuffer", &[Value::from_i32(8), opts])
        .unwrap();
    let _abg = h.roots().pin(ab);

    let dv = h.call_global("DataView", &[ab]).unwrap();
    let _dvg = h.roots().pin(dv);
    h.call_method(
        dv,
        "setInt32",
        &[Value::from_i32(0), Value::from_i32(0x12345678), Value::TRUE],
    )
    .unwrap();
    assert_eq!(
        h.call_method(dv, "getInt32", &[Value::from_i32(0), Value::TRUE])
            .unwrap()
            .as_f64()
            .unwrap(),
        0x12345678 as f64
    );

    let i32a = h.call_global("Int32Array", &[ab]).unwrap();
    let _i32g = h.roots().pin(i32a);
    let atomics = h.get_property(h.global_object(), &key("Atomics")).unwrap();
    let prev = h
        .call_method(
            atomics,
            "add",
            &[i32a, Value::from_i32(1), Value::from_i32(5)],
        )
        .unwrap();
    assert_eq!(prev.as_f64().unwrap(), 0.0);
    assert_eq!(
        h.call_method(atomics, "load", &[i32a, Value::from_i32(1)])
            .unwrap()
            .as_f64()
            .unwrap(),
        5.0
    );

    // Resize e detach seguro
    h.call_method(ab, "resize", &[Value::from_i32(12)]).unwrap();
    assert_eq!(
        h.get_property(ab, &key("byteLength"))
            .unwrap()
            .as_f64()
            .unwrap(),
        12.0
    );
    let transferred = h.call_method(ab, "transfer", &[]).unwrap();
    assert_eq!(
        h.get_property(transferred, &key("byteLength"))
            .unwrap()
            .as_f64()
            .unwrap(),
        12.0
    );
    assert!(matches!(
        h.call_method(dv, "getInt8", &[Value::from_i32(0)]),
        Err(HostError::TypeError(_))
    ));
}

#[test]
fn std10_proxy_and_reflect() {
    let mut h = TestHost::new();
    let target = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let handler = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let _g = (h.roots().pin(target), h.roots().pin(handler));
    h.set_property(target, &key("x"), Value::from_i32(10))
        .unwrap();

    let get_trap = h
        .register_native("get", 3, false, |host, _t, args| {
            let tgt = args[0];
            let prop = host.to_property_key(args[1])?;
            let v = host.get_property(tgt, &prop)?;
            Ok(Value::from_f64(v.as_f64().unwrap_or(0.0) * 2.0))
        })
        .unwrap();
    h.set_property(handler, &key("get"), get_trap).unwrap();

    let proxy = h.call_global("Proxy", &[target, handler]).unwrap();
    let _pg = h.roots().pin(proxy);
    let reflect = h.get_property(h.global_object(), &key("Reflect")).unwrap();
    let x_key = h.intern_utf8("x").unwrap();
    let got = h.call_method(reflect, "get", &[proxy, x_key]).unwrap();
    assert_eq!(got.as_f64().unwrap(), 20.0);

    // Revoke
    crate::std10_proxy_reflect::revoke_proxy(&mut h, proxy).unwrap();
    assert!(matches!(
        h.call_method(reflect, "get", &[proxy, x_key]),
        Err(HostError::TypeError(_))
    ));
}

#[test]
fn std11_intl_subset() {
    let mut h = TestHost::new();
    let intl = h.get_property(h.global_object(), &key("Intl")).unwrap();
    let nf_ctor = h.get_property(intl, &key("NumberFormat")).unwrap();
    let opts = h.alloc_object(h.intrinsics.object_proto).unwrap();
    let _og = h.roots().pin(opts);
    let pct = h.intern_utf8("percent").unwrap();
    h.set_property(opts, &key("style"), pct).unwrap();
    let en_us = h.intern_utf8("en-US").unwrap();
    let nf = h.call(nf_ctor, Value::UNDEFINED, &[en_us, opts]).unwrap();
    let formatted = h
        .call_method(nf, "format", &[Value::from_f64(0.25)])
        .unwrap();
    assert_eq!(value_to_utf8(&mut h, formatted).unwrap(), "25%");

    let pr_ctor = h.get_property(intl, &key("PluralRules")).unwrap();
    let pr = h.call(pr_ctor, Value::UNDEFINED, &[]).unwrap();
    let one = h.call_method(pr, "select", &[Value::from_i32(1)]).unwrap();
    assert_eq!(value_to_utf8(&mut h, one).unwrap(), "one");
}
