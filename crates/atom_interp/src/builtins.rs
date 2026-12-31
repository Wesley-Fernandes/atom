//! Objeto global, prótotipos e funções nativas provisórias (BC-04 em diante).
//!
//! A biblioteca padrão completa pertence à Fase 4; aqui ficam os intrínsecos
//! necessários para escopos, funções, classes, exceções e iteração.

use atom_objects::{PropertyKey, object_get};
use atom_value::Value;

use crate::RuntimeError;
use crate::env;
use crate::interp::Interpreter;
use crate::object::{
    self, HeapKind, PropertyLookup, alloc_array_value, alloc_object_value, alloc_object_with_proto,
    define_own_data, get_property, heap_kind, hidden_set, is_object_like, own_keys,
};

/// Gera IDs sequenciais para as funções nativas.
macro_rules! ids {
    ($($name:ident),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum NativeId { $($name),* }
        impl NativeId {
            pub(crate) fn from_i32(value: i32) -> Option<Self> {
                let all = [$(Self::$name),*];
                all.get(value as usize).copied()
            }
            fn to_i32(self) -> i32 {
                let all = [$(Self::$name),*];
                all.iter().position(|id| *id == self).unwrap_or(0) as i32
            }
        }
    };
}

ids! {
    Print,
    ObjectCtor, ObjectKeys, ObjectGetPrototypeOf, ObjectSetPrototypeOf, ObjectCreate,
    ObjectAssign, ObjectHasOwn, ObjectPrototypeToString, ObjectPrototypeValueOf,
    ArrayCtor, ArrayIsArray, ArrayPush, ArrayPop, ArrayJoin, ArraySlice, ArrayIndexOf,
    ArrayIncludes, ArrayReverse, ArrayConcat, ArrayShift, ArrayUnshift,
    StringCtor, StringFromCharCode, StringCharAt, StringCharCodeAt, StringSlice,
    StringIndexOf, StringIncludes, StringToUpperCase, StringToLowerCase, StringTrim,
    StringRepeat, StringStartsWith, StringEndsWith, StringSplit, StringConcat,
    StringToString, StringValueOf,
    NumberCtor, NumberIsNaN, NumberIsFinite, NumberToString, NumberValueOf,
    BooleanCtor, BooleanToString, BooleanValueOf,
    ErrorCtor, TypeErrorCtor, RangeErrorCtor, ReferenceErrorCtor, SyntaxErrorCtor,
    ErrorToString, GlobalIsNaN, GlobalIsFinite,
    FunctionPrototypeCall, FunctionPrototypeApply,
    PromiseCtor, PromiseThen, PromiseResolve, PromiseReject, PromiseRace, PromiseCatch,
    PromiseResolveFn, PromiseRejectFn, AsyncResumeFn,
    Eval, FunctionCtor,
    GeneratorNext, GeneratorReturn, GeneratorThrow,
}

/// Tipo de erro JavaScript criado pelo motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    Error,
    TypeError,
    RangeError,
    ReferenceError,
    SyntaxError,
}

fn error_proto(rt: &crate::runtime::Runtime, kind: ErrorKind) -> Value {
    match kind {
        ErrorKind::Error => rt.intrinsics.error_proto,
        ErrorKind::TypeError => rt.intrinsics.type_error_proto,
        ErrorKind::RangeError => rt.intrinsics.range_error_proto,
        ErrorKind::ReferenceError => rt.intrinsics.reference_error_proto,
        ErrorKind::SyntaxError => rt.intrinsics.syntax_error_proto,
    }
}

/// Cria um objeto de erro com `name`/`message` próprios.
pub(crate) fn new_error(
    rt: &mut crate::runtime::Runtime,
    kind: ErrorKind,
    message: &str,
) -> Result<Value, RuntimeError> {
    let proto = error_proto(rt, kind);
    let error = alloc_object_with_proto(rt, proto)?;
    let guard = rt.roots.pin(error);
    let name_text = match kind {
        ErrorKind::Error => "Error",
        ErrorKind::TypeError => "TypeError",
        ErrorKind::RangeError => "RangeError",
        ErrorKind::ReferenceError => "ReferenceError",
        ErrorKind::SyntaxError => "SyntaxError",
    };
    let name = rt.intern_ascii(name_text)?;
    let name_guard = rt.roots.pin(name);
    define_own_data(rt, error, &PropertyKey::from_utf8("name"), name)?;
    drop(name_guard);
    let message_value = rt.alloc_text(message)?;
    define_own_data(rt, error, &PropertyKey::from_utf8("message"), message_value)?;
    drop(guard);
    Ok(error)
}

/// Cria uma função nativa com `name`, `length` e protótipo de função.
pub(crate) fn create_native_function(
    rt: &mut crate::runtime::Runtime,
    id: NativeId,
    name: &str,
    length: u32,
    constructable: bool,
) -> Result<Value, RuntimeError> {
    let proto = rt.intrinsics.function_proto;
    let data = atom_objects::FunctionData::new(
        None,
        Value::UNDEFINED,
        Value::UNDEFINED,
        Value::UNDEFINED,
        Value::UNDEFINED,
        Some(id.to_i32()),
        constructable,
    );
    let function = crate::object::alloc_function_with_proto(rt, proto, data)?;
    let guard = rt.roots.pin(function);
    let name_value = rt.intern_ascii(name)?;
    let name_guard = rt.roots.pin(name_value);
    define_own_data(rt, function, &PropertyKey::from_utf8("name"), name_value)?;
    drop(name_guard);
    define_own_data(
        rt,
        function,
        &PropertyKey::from_utf8("length"),
        Value::from_f64(f64::from(length)),
    )?;
    drop(guard);
    Ok(function)
}

fn define_method(
    rt: &mut crate::runtime::Runtime,
    target: Value,
    key: &str,
    id: NativeId,
    length: u32,
) -> Result<(), RuntimeError> {
    let function = create_native_function(rt, id, key, length, false)?;
    let guard = rt.roots.pin(function);
    define_own_data(rt, target, &PropertyKey::from_utf8(key), function)?;
    drop(guard);
    Ok(())
}

fn create_function_kind_proto(
    rt: &mut crate::runtime::Runtime,
    name: &str,
) -> Result<Value, RuntimeError> {
    let parent = rt.intrinsics.function_proto;
    let proto = plain_object_with_proto(rt, parent)?;
    let guard = rt.roots.pin(proto);
    let ctor = create_native_function(rt, NativeId::FunctionCtor, name, 1, true)?;
    let ctor_guard = rt.roots.pin(ctor);
    define_own_data(rt, ctor, &PropertyKey::from_utf8("prototype"), proto)?;
    define_own_data(rt, proto, &PropertyKey::from_utf8("constructor"), ctor)?;
    drop(ctor_guard);
    drop(guard);
    rt.keep(proto);
    Ok(proto)
}

fn define_constructor(
    rt: &mut crate::runtime::Runtime,
    key: &str,
    id: NativeId,
    length: u32,
    prototype: Value,
) -> Result<Value, RuntimeError> {
    let function = create_native_function(rt, id, key, length, true)?;
    let guard = rt.roots.pin(function);
    define_own_data(
        rt,
        function,
        &PropertyKey::from_utf8("prototype"),
        prototype,
    )?;
    define_own_data(
        rt,
        prototype,
        &PropertyKey::from_utf8("constructor"),
        function,
    )?;
    let global = rt.global_object;
    define_own_data(rt, global, &PropertyKey::from_utf8(key), function)?;
    drop(guard);
    Ok(function)
}

fn define_global(rt: &mut crate::runtime::Runtime, name: &str, value: Value) {
    let key = PropertyKey::from_utf8(name);
    let _ = define_own_data(rt, rt.global_object, &key, value);
}

fn plain_object_with_proto(
    rt: &mut crate::runtime::Runtime,
    proto: Value,
) -> Result<Value, RuntimeError> {
    let value = atom_objects::alloc_object(&mut rt.heap)?;
    let guard = rt.roots.pin(value);
    hidden_set(rt, value, "proto", proto)?;
    drop(guard);
    Ok(value)
}

/// Inicializa prótotipos, construtores e objeto global.
pub(crate) fn init(rt: &mut crate::runtime::Runtime) {
    let object_proto = plain_object_with_proto(rt, Value::NULL).expect("object proto");
    rt.keep(object_proto);
    rt.intrinsics.object_proto = object_proto;

    let function_proto = plain_object_with_proto(rt, object_proto).expect("function proto");
    rt.keep(function_proto);
    rt.intrinsics.function_proto = function_proto;

    let array_proto = atom_objects::alloc_array(&mut rt.heap).expect("array proto");
    let guard = rt.roots.pin(array_proto);
    let _ = hidden_set(rt, array_proto, "proto", object_proto);
    drop(guard);
    rt.keep(array_proto);
    rt.intrinsics.array_proto = array_proto;

    for slot in 0..5 {
        let proto = plain_object_with_proto(rt, object_proto).expect("proto");
        rt.keep(proto);
        match slot {
            0 => rt.intrinsics.string_proto = proto,
            1 => rt.intrinsics.number_proto = proto,
            2 => rt.intrinsics.boolean_proto = proto,
            3 => rt.intrinsics.error_proto = proto,
            _ => {}
        }
    }
    for kind in 0..4 {
        let proto = plain_object_with_proto(rt, rt.intrinsics.error_proto).expect("error proto");
        rt.keep(proto);
        match kind {
            0 => rt.intrinsics.type_error_proto = proto,
            1 => rt.intrinsics.range_error_proto = proto,
            2 => rt.intrinsics.reference_error_proto = proto,
            _ => rt.intrinsics.syntax_error_proto = proto,
        }
    }

    let global = plain_object_with_proto(rt, object_proto).expect("global");
    rt.keep(global);
    rt.global_object = global;
    let global_env = env::create_env(rt, None, true, None).expect("global env");
    rt.keep(Value::from_cell(global_env));
    rt.global_env = Some(global_env);

    define_global(rt, "undefined", Value::UNDEFINED);
    define_global(rt, "NaN", Value::from_f64(f64::NAN));
    define_global(rt, "Infinity", Value::from_f64(f64::INFINITY));
    define_global(rt, "globalThis", global);

    let eval_fn = create_native_function(rt, NativeId::Eval, "eval", 1, false).expect("eval");
    define_global(rt, "eval", eval_fn);
    let _ = define_constructor(rt, "Function", NativeId::FunctionCtor, 1, function_proto);
    let print = create_native_function(rt, NativeId::Print, "print", 0, false).expect("print");
    define_global(rt, "print", print);
    let console = plain_object_with_proto(rt, object_proto).expect("console");
    let log = create_native_function(rt, NativeId::Print, "log", 0, false).expect("log");
    let key = PropertyKey::from_utf8("log");
    let _ = define_own_data(rt, console, &key, log);
    define_global(rt, "console", console);

    let is_nan = create_native_function(rt, NativeId::GlobalIsNaN, "isNaN", 1, false);
    if let Ok(function) = is_nan {
        define_global(rt, "isNaN", function);
    }
    let is_finite = create_native_function(rt, NativeId::GlobalIsFinite, "isFinite", 1, false);
    if let Ok(function) = is_finite {
        define_global(rt, "isFinite", function);
    }

    let _ = define_constructor(rt, "Object", NativeId::ObjectCtor, 1, object_proto);
    let _ = define_constructor(rt, "Array", NativeId::ArrayCtor, 1, array_proto);
    let _ = define_constructor(
        rt,
        "String",
        NativeId::StringCtor,
        1,
        rt.intrinsics.string_proto,
    );
    let _ = define_constructor(
        rt,
        "Number",
        NativeId::NumberCtor,
        1,
        rt.intrinsics.number_proto,
    );
    let _ = define_constructor(
        rt,
        "Boolean",
        NativeId::BooleanCtor,
        1,
        rt.intrinsics.boolean_proto,
    );
    let error_proto_value = rt.intrinsics.error_proto;
    let _ = define_constructor(rt, "Error", NativeId::ErrorCtor, 1, error_proto_value);
    let _ = define_constructor(
        rt,
        "TypeError",
        NativeId::TypeErrorCtor,
        1,
        rt.intrinsics.type_error_proto,
    );
    let _ = define_constructor(
        rt,
        "RangeError",
        NativeId::RangeErrorCtor,
        1,
        rt.intrinsics.range_error_proto,
    );
    let _ = define_constructor(
        rt,
        "ReferenceError",
        NativeId::ReferenceErrorCtor,
        1,
        rt.intrinsics.reference_error_proto,
    );
    let _ = define_constructor(
        rt,
        "SyntaxError",
        NativeId::SyntaxErrorCtor,
        1,
        rt.intrinsics.syntax_error_proto,
    );

    let generator_proto = plain_object_with_proto(rt, object_proto).expect("generator proto");
    rt.keep(generator_proto);
    rt.intrinsics.generator_proto = generator_proto;
    let _ = define_method(rt, generator_proto, "next", NativeId::GeneratorNext, 1);
    let _ = define_method(rt, generator_proto, "return", NativeId::GeneratorReturn, 1);
    let _ = define_method(rt, generator_proto, "throw", NativeId::GeneratorThrow, 1);

    rt.intrinsics.generator_function_proto =
        create_function_kind_proto(rt, "GeneratorFunction").expect("GeneratorFunction proto");
    rt.intrinsics.async_function_proto =
        create_function_kind_proto(rt, "AsyncFunction").expect("AsyncFunction proto");
    rt.intrinsics.async_generator_function_proto =
        create_function_kind_proto(rt, "AsyncGeneratorFunction")
            .expect("AsyncGeneratorFunction proto");

    let promise_proto = plain_object_with_proto(rt, object_proto).expect("promise proto");
    rt.keep(promise_proto);
    rt.intrinsics.promise_proto = promise_proto;
    let _ = define_method(rt, promise_proto, "then", NativeId::PromiseThen, 2);
    let _ = define_method(rt, promise_proto, "catch", NativeId::PromiseCatch, 1);
    if let Ok(promise_ctor) =
        define_constructor(rt, "Promise", NativeId::PromiseCtor, 1, promise_proto)
    {
        let _ = define_method(rt, promise_ctor, "resolve", NativeId::PromiseResolve, 1);
        let _ = define_method(rt, promise_ctor, "reject", NativeId::PromiseReject, 1);
        let _ = define_method(rt, promise_ctor, "race", NativeId::PromiseRace, 1);
    }

    let _ = install_methods(rt);
}

fn install_methods(rt: &mut crate::runtime::Runtime) -> Result<(), RuntimeError> {
    let object_proto = rt.intrinsics.object_proto;
    define_method(
        rt,
        object_proto,
        "hasOwnProperty",
        NativeId::ObjectHasOwn,
        1,
    )?;
    define_method(
        rt,
        object_proto,
        "toString",
        NativeId::ObjectPrototypeToString,
        0,
    )?;
    define_method(
        rt,
        object_proto,
        "valueOf",
        NativeId::ObjectPrototypeValueOf,
        0,
    )?;

    let function_proto = rt.intrinsics.function_proto;
    define_method(
        rt,
        function_proto,
        "call",
        NativeId::FunctionPrototypeCall,
        1,
    )?;
    define_method(
        rt,
        function_proto,
        "apply",
        NativeId::FunctionPrototypeApply,
        2,
    )?;

    for name in ["name", "message"] {
        let key = PropertyKey::from_utf8(name);
        let text = if name == "name" { "Error" } else { "" };
        let value = rt.intern_ascii(text)?;
        define_own_data(rt, rt.intrinsics.error_proto, &key, value)?;
    }
    for (proto, name) in [
        (rt.intrinsics.type_error_proto, "TypeError"),
        (rt.intrinsics.range_error_proto, "RangeError"),
        (rt.intrinsics.reference_error_proto, "ReferenceError"),
        (rt.intrinsics.syntax_error_proto, "SyntaxError"),
    ] {
        let value = rt.intern_ascii(name)?;
        define_own_data(rt, proto, &PropertyKey::from_utf8("name"), value)?;
    }
    let error_proto = rt.intrinsics.error_proto;
    define_method(rt, error_proto, "toString", NativeId::ErrorToString, 0)?;

    let array_proto = rt.intrinsics.array_proto;
    for (name, id, len) in [
        ("push", NativeId::ArrayPush, 1),
        ("pop", NativeId::ArrayPop, 0),
        ("join", NativeId::ArrayJoin, 1),
        ("slice", NativeId::ArraySlice, 2),
        ("indexOf", NativeId::ArrayIndexOf, 1),
        ("includes", NativeId::ArrayIncludes, 1),
        ("reverse", NativeId::ArrayReverse, 0),
        ("concat", NativeId::ArrayConcat, 1),
        ("shift", NativeId::ArrayShift, 0),
        ("unshift", NativeId::ArrayUnshift, 1),
        ("toString", NativeId::ArrayJoin, 0),
    ] {
        define_method(rt, array_proto, name, id, len)?;
    }

    let string_proto = rt.intrinsics.string_proto;
    for (name, id, len) in [
        ("charAt", NativeId::StringCharAt, 1),
        ("charCodeAt", NativeId::StringCharCodeAt, 1),
        ("slice", NativeId::StringSlice, 2),
        ("indexOf", NativeId::StringIndexOf, 1),
        ("includes", NativeId::StringIncludes, 1),
        ("toUpperCase", NativeId::StringToUpperCase, 0),
        ("toLowerCase", NativeId::StringToLowerCase, 0),
        ("trim", NativeId::StringTrim, 0),
        ("repeat", NativeId::StringRepeat, 1),
        ("startsWith", NativeId::StringStartsWith, 1),
        ("endsWith", NativeId::StringEndsWith, 1),
        ("split", NativeId::StringSplit, 2),
        ("concat", NativeId::StringConcat, 1),
        ("toString", NativeId::StringToString, 0),
        ("valueOf", NativeId::StringValueOf, 0),
    ] {
        define_method(rt, string_proto, name, id, len)?;
    }
    let from_char_code =
        create_native_function(rt, NativeId::StringFromCharCode, "fromCharCode", 1, false)?;
    let string_ctor = global_property(rt, "String");
    if let Some(ctor) = string_ctor {
        let guard = rt.roots.pin(from_char_code);
        define_own_data(
            rt,
            ctor,
            &PropertyKey::from_utf8("fromCharCode"),
            from_char_code,
        )?;
        drop(guard);
    }

    let number_proto = rt.intrinsics.number_proto;
    define_method(rt, number_proto, "toString", NativeId::NumberToString, 1)?;
    define_method(rt, number_proto, "valueOf", NativeId::NumberValueOf, 0)?;
    let boolean_proto = rt.intrinsics.boolean_proto;
    define_method(rt, boolean_proto, "toString", NativeId::BooleanToString, 0)?;
    define_method(rt, boolean_proto, "valueOf", NativeId::BooleanValueOf, 0)?;

    let object_ctor = global_property(rt, "Object");
    if let Some(ctor) = object_ctor {
        for (name, id, len) in [
            ("keys", NativeId::ObjectKeys, 1),
            ("getPrototypeOf", NativeId::ObjectGetPrototypeOf, 1),
            ("setPrototypeOf", NativeId::ObjectSetPrototypeOf, 2),
            ("create", NativeId::ObjectCreate, 2),
            ("assign", NativeId::ObjectAssign, 2),
            ("hasOwn", NativeId::ObjectHasOwn, 2),
        ] {
            define_method(rt, ctor, name, id, len)?;
        }
    }
    let array_ctor = global_property(rt, "Array");
    if let Some(ctor) = array_ctor {
        define_method(rt, ctor, "isArray", NativeId::ArrayIsArray, 1)?;
    }
    let number_ctor = global_property(rt, "Number");
    if let Some(ctor) = number_ctor {
        define_method(rt, ctor, "isNaN", NativeId::NumberIsNaN, 1)?;
        define_method(rt, ctor, "isFinite", NativeId::NumberIsFinite, 1)?;
    }
    Ok(())
}

fn global_property(rt: &crate::runtime::Runtime, name: &str) -> Option<Value> {
    object_get(
        &rt.heap,
        &rt.shapes,
        rt.global_object,
        &PropertyKey::from_utf8(name),
    )
}

fn arg(args: &[Value], index: usize) -> Value {
    args.get(index).copied().unwrap_or(Value::UNDEFINED)
}

#[allow(dead_code)]
fn is_array_index_key(key: &PropertyKey) -> Option<u32> {
    key.array_index()
}

/// Executa uma função nativa.
pub(crate) fn call_native(
    interp: &mut Interpreter,
    id: NativeId,
    this: Value,
    args: &[Value],
    _construct: bool,
    callee: Value,
) -> Result<Value, RuntimeError> {
    match id {
        NativeId::FunctionPrototypeCall => return function_call(interp, this, args),
        NativeId::FunctionPrototypeApply => return function_apply(interp, this, args),
        NativeId::PromiseCtor
        | NativeId::PromiseThen
        | NativeId::PromiseResolve
        | NativeId::PromiseReject
        | NativeId::PromiseRace
        | NativeId::PromiseCatch
        | NativeId::PromiseResolveFn
        | NativeId::PromiseRejectFn
        | NativeId::AsyncResumeFn => {
            return crate::promise::promise_method(interp, id, this, args, callee);
        }
        NativeId::GeneratorNext | NativeId::GeneratorReturn | NativeId::GeneratorThrow => {
            return crate::generator::generator_method(interp, id, this, args);
        }
        NativeId::Eval => return crate::eval::eval_call(interp, args),
        NativeId::FunctionCtor => return crate::eval::function_constructor(interp, args),
        _ => {}
    }
    let rt = interp.runtime_mut();
    match id {
        NativeId::Print => {
            use std::io::Write;
            if args.len() == 1 {
                let text = rt.coerce_string(args[0])?;
                let s = rt.string_text(text).unwrap_or_default();
                let _ = rt.stdout_buf.write_all(s.as_bytes());
                let _ = rt.stdout_buf.write_all(b"\n");
            } else {
                for (i, value) in args.iter().enumerate() {
                    if i > 0 {
                        let _ = rt.stdout_buf.write_all(b" ");
                    }
                    let text = rt.coerce_string(*value)?;
                    let s = rt.string_text(text).unwrap_or_default();
                    let _ = rt.stdout_buf.write_all(s.as_bytes());
                }
                let _ = rt.stdout_buf.write_all(b"\n");
            }
            Ok(Value::UNDEFINED)
        }
        NativeId::GlobalIsNaN => {
            let number = rt.coerce_number(arg(args, 0))?;
            Ok(Value::from_bool(number.is_nan()))
        }
        NativeId::GlobalIsFinite => {
            let number = rt.coerce_number(arg(args, 0))?;
            Ok(Value::from_bool(number.is_finite()))
        }
        NativeId::ObjectCtor => {
            let value = arg(args, 0);
            if is_object_like(rt, value) || rt.is_function(value) {
                Ok(value)
            } else {
                alloc_object_value(rt)
            }
        }
        NativeId::ArrayCtor => {
            let array = alloc_array_value(rt)?;
            if args.len() == 1 && arg(args, 0).is_number() {
                let number = rt.coerce_number(arg(args, 0))?;
                if number < 0.0 || number > f64::from(u32::MAX) || number.fract() != 0.0 {
                    return Err(RuntimeError::TypeError(
                        "comprimento de array inválido".to_string(),
                    ));
                }
                let guard = rt.roots.pin(array);
                atom_objects::array_set_length(&mut rt.heap, array, number as u32)?;
                drop(guard);
            } else {
                let guard = rt.roots.pin(array);
                for (index, value) in args.iter().enumerate() {
                    atom_objects::array_set(&mut rt.heap, array, index as u32, *value)?;
                }
                drop(guard);
            }
            Ok(array)
        }
        NativeId::StringCtor => {
            let value = arg(args, 0);
            if args.is_empty() {
                rt.alloc_text("")
            } else {
                rt.coerce_string(value)
            }
        }
        NativeId::NumberCtor => {
            let value = if args.is_empty() {
                0.0
            } else {
                rt.coerce_number(arg(args, 0))?
            };
            Ok(Value::from_f64(value))
        }
        NativeId::BooleanCtor => Ok(Value::from_bool(rt.coerce_boolean(arg(args, 0)))),
        NativeId::ErrorCtor
        | NativeId::TypeErrorCtor
        | NativeId::RangeErrorCtor
        | NativeId::ReferenceErrorCtor
        | NativeId::SyntaxErrorCtor => {
            let kind = match id {
                NativeId::ErrorCtor => ErrorKind::Error,
                NativeId::TypeErrorCtor => ErrorKind::TypeError,
                NativeId::RangeErrorCtor => ErrorKind::RangeError,
                NativeId::ReferenceErrorCtor => ErrorKind::ReferenceError,
                _ => ErrorKind::SyntaxError,
            };
            let mut message = String::new();
            if !arg(args, 0).is_undefined() {
                let text = rt.coerce_string(arg(args, 0))?;
                message = rt.string_text(text).unwrap_or_default();
            }
            new_error(rt, kind, &message)
        }
        NativeId::ObjectKeys => {
            let target = arg(args, 0);
            let keys = own_keys(rt, target)?;
            let array = alloc_array_value(rt)?;
            let guard = rt.roots.pin(array);
            for (index, key) in keys.iter().enumerate() {
                let key_value = object::key_to_string(rt, key)?;
                atom_objects::array_set(&mut rt.heap, array, index as u32, key_value)?;
            }
            drop(guard);
            Ok(array)
        }
        NativeId::ObjectGetPrototypeOf => {
            let target = arg(args, 0);
            let proto = object::get_proto(rt, target);
            Ok(if proto == Value::NULL {
                Value::NULL
            } else {
                proto
            })
        }
        NativeId::ObjectSetPrototypeOf => {
            let target = arg(args, 0);
            let proto = arg(args, 1);
            if !is_object_like(rt, target) {
                return Err(RuntimeError::TypeError(
                    "Object.setPrototypeOf exige objeto".to_string(),
                ));
            }
            if !proto.is_null() && !is_object_like(rt, proto) {
                return Err(RuntimeError::TypeError("protótipo inválido".to_string()));
            }
            hidden_set(rt, target, "proto", proto)?;
            Ok(target)
        }
        NativeId::ObjectCreate => {
            let proto = arg(args, 0);
            if !proto.is_null() && !is_object_like(rt, proto) {
                return Err(RuntimeError::TypeError(
                    "Object.create exige objeto ou null".to_string(),
                ));
            }
            plain_object_with_proto(rt, proto)
        }
        NativeId::ObjectAssign => {
            let target = arg(args, 0);
            if !is_object_like(rt, target) {
                return Err(RuntimeError::TypeError(
                    "Object.assign exige objeto destino".to_string(),
                ));
            }
            let guard = rt.roots.pin(target);
            for source in args.iter().skip(1) {
                if !is_object_like(rt, *source) && !rt.is_string(*source) {
                    continue;
                }
                let keys = own_keys(rt, *source)?;
                for key in keys {
                    if let PropertyLookup::Data(value) = get_property(rt, *source, &key) {
                        define_own_data(rt, target, &key, value)?;
                    }
                }
            }
            drop(guard);
            Ok(target)
        }
        NativeId::ObjectHasOwn => {
            let target = arg(args, 0);
            let key = object::to_property_key(rt, arg(args, 1))?;
            Ok(Value::from_bool(object::has_own_property(rt, target, &key)))
        }
        NativeId::ObjectPrototypeToString => {
            let kind = heap_kind(rt, this);
            let tag = match kind {
                Some(HeapKind::Array) => "[object Array]",
                Some(HeapKind::String) => "[object String]",
                Some(HeapKind::Object) if rt.is_function(this) => "[object Function]",
                Some(HeapKind::Object) => "[object Object]",
                None if this.is_number() => "[object Number]",
                None if this.is_boolean() => "[object Boolean]",
                None if this.is_undefined() => "[object Undefined]",
                None if this.is_null() => "[object Null]",
                None if rt.is_string(this) => "[object String]",
                None => "[object Object]",
            };
            rt.intern_ascii(tag)
        }
        NativeId::ObjectPrototypeValueOf => {
            if is_object_like(rt, this) || rt.is_function(this) {
                Ok(this)
            } else {
                Err(RuntimeError::TypeError("valueOf exige objeto".to_string()))
            }
        }
        NativeId::ArrayIsArray => Ok(Value::from_bool(rt.is_array(arg(args, 0)))),
        NativeId::ArrayPush => array_push(rt, this, args),
        NativeId::ArrayPop => array_pop(rt, this),
        NativeId::ArrayShift => array_shift(rt, this),
        NativeId::ArrayUnshift => array_unshift(rt, this, args),
        NativeId::ArrayJoin => array_join(rt, this, arg(args, 0)),
        NativeId::ArraySlice => array_slice(rt, this, arg(args, 0), arg(args, 1)),
        NativeId::ArrayIndexOf => array_index_of(rt, this, arg(args, 0), false),
        NativeId::ArrayIncludes => array_index_of(rt, this, arg(args, 0), true),
        NativeId::ArrayReverse => array_reverse(rt, this),
        NativeId::ArrayConcat => array_concat(rt, this, args),
        NativeId::StringFromCharCode => {
            let mut units = Vec::with_capacity(args.len());
            for value in args {
                let number = rt.coerce_number(*value)?;
                let code = number as i64 as u16;
                units.push(code);
            }
            rt.alloc_units(&units)
        }
        NativeId::StringCharAt => string_char_at(rt, this, arg(args, 0)),
        NativeId::StringCharCodeAt => string_char_code_at(rt, this, arg(args, 0)),
        NativeId::StringSlice => string_slice(rt, this, arg(args, 0), arg(args, 1)),
        NativeId::StringIndexOf => string_index_of(rt, this, arg(args, 0), arg(args, 1)),
        NativeId::StringIncludes => string_includes(rt, this, arg(args, 0), arg(args, 1)),
        NativeId::StringToUpperCase => string_case(rt, this, true),
        NativeId::StringToLowerCase => string_case(rt, this, false),
        NativeId::StringTrim => string_trim(rt, this),
        NativeId::StringRepeat => string_repeat(rt, this, arg(args, 0)),
        NativeId::StringStartsWith => {
            string_starts_ends(rt, this, arg(args, 0), arg(args, 1), true)
        }
        NativeId::StringEndsWith => string_starts_ends(rt, this, arg(args, 0), arg(args, 1), false),
        NativeId::StringSplit => string_split(rt, this, arg(args, 0), arg(args, 1)),
        NativeId::StringConcat => {
            let mut result = rs_to_value(rt, this)?;
            for value in args {
                let text = rt.coerce_string(*value)?;
                let left = result;
                let guard = rt.roots.pin(left);
                let guard2 = rt.roots.pin(text);
                result = rt.concat_strings(left, text)?;
                drop(guard2);
                drop(guard);
            }
            Ok(result)
        }
        NativeId::StringToString | NativeId::StringValueOf => string_this(rt, this),
        NativeId::NumberIsNaN => {
            let value = arg(args, 0);
            Ok(Value::from_bool(
                value.is_number() && value.as_f64().is_ok_and(f64::is_nan),
            ))
        }
        NativeId::NumberIsFinite => {
            let value = arg(args, 0);
            Ok(Value::from_bool(
                value.is_number() && value.as_f64().is_ok_and(f64::is_finite),
            ))
        }
        NativeId::NumberToString => number_to_string(rt, this, arg(args, 0)),
        NativeId::NumberValueOf => {
            if this.is_number() {
                Ok(this)
            } else {
                Err(RuntimeError::TypeError(
                    "Number.prototype.valueOf exige número".to_string(),
                ))
            }
        }
        NativeId::BooleanToString => {
            let value = boolean_this(this)?;
            rt.intern_ascii(if value { "true" } else { "false" })
        }
        NativeId::BooleanValueOf => Ok(Value::from_bool(boolean_this(this)?)),
        NativeId::ErrorToString => error_to_string(rt, this),
        NativeId::FunctionPrototypeCall
        | NativeId::FunctionPrototypeApply
        | NativeId::PromiseCtor
        | NativeId::PromiseThen
        | NativeId::PromiseResolve
        | NativeId::PromiseReject
        | NativeId::PromiseRace
        | NativeId::PromiseCatch
        | NativeId::PromiseResolveFn
        | NativeId::PromiseRejectFn
        | NativeId::AsyncResumeFn
        | NativeId::Eval
        | NativeId::FunctionCtor
        | NativeId::GeneratorNext
        | NativeId::GeneratorReturn
        | NativeId::GeneratorThrow => Err(RuntimeError::TypeError(
            "chamada nativa inválida".to_string(),
        )),
    }
}

fn boolean_this(this: Value) -> Result<bool, RuntimeError> {
    if let Some(value) = this.as_bool() {
        return Ok(value);
    }
    Err(RuntimeError::TypeError(
        "Boolean.prototype exige booleano".to_string(),
    ))
}

fn rs_to_value(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    if rt.is_string(this) {
        Ok(this)
    } else {
        rt.coerce_string(this)
    }
}

fn string_this(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    if rt.is_string(this) {
        Ok(this)
    } else {
        Err(RuntimeError::TypeError(
            "String.prototype exige string".to_string(),
        ))
    }
}

fn array_length_arg(rt: &mut crate::runtime::Runtime, this: Value) -> Result<u32, RuntimeError> {
    if let Some(length) = atom_objects::array_length(&rt.heap, this) {
        return Ok(length);
    }
    let key = PropertyKey::from_utf8("length");
    match get_property(rt, this, &key) {
        PropertyLookup::Data(value) => {
            let number = rt.coerce_number(value)?;
            if number < 0.0 || number > f64::from(u32::MAX) || number.fract() != 0.0 {
                return Err(RuntimeError::RangeError("comprimento inválido".to_string()));
            }
            Ok(number as u32)
        }
        _ => Ok(0),
    }
}

fn array_push(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if rt.is_array(this) {
        let mut length = array_length_arg(rt, this)?;
        let guard = rt.roots.pin(this);
        let args_guard: Vec<_> = args.iter().map(|value| rt.roots.pin(*value)).collect();
        for value in args {
            atom_objects::array_set(&mut rt.heap, this, length, *value)?;
            length += 1;
        }
        drop(args_guard);
        drop(guard);
        return Ok(Value::from_f64(f64::from(length)));
    }
    if is_object_like(rt, this) {
        let mut length = array_length_arg(rt, this)?;
        let guard = rt.roots.pin(this);
        for value in args {
            let key = PropertyKey::from_utf8(&length.to_string());
            define_own_data(rt, this, &key, *value)?;
            length += 1;
        }
        let key = PropertyKey::from_utf8("length");
        define_own_data(rt, this, &key, Value::from_f64(f64::from(length)))?;
        drop(guard);
        return Ok(Value::from_f64(f64::from(length)));
    }
    Err(RuntimeError::TypeError(
        "Array.prototype.push exige objeto".to_string(),
    ))
}

fn array_pop(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    if !rt.is_array(this) {
        return Err(RuntimeError::TypeError(
            "Array.prototype.pop exige array".to_string(),
        ));
    }
    let length = array_length_arg(rt, this)?;
    if length == 0 {
        return Ok(Value::UNDEFINED);
    }
    let last = length - 1;
    let value = atom_objects::array_get(&rt.heap, this, last).unwrap_or(Value::UNDEFINED);
    atom_objects::array_delete(&mut rt.heap, this, last)?;
    atom_objects::array_set_length(&mut rt.heap, this, last)?;
    Ok(value)
}

fn array_shift(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    if !rt.is_array(this) {
        return Err(RuntimeError::TypeError(
            "Array.prototype.shift exige array".to_string(),
        ));
    }
    let length = array_length_arg(rt, this)?;
    if length == 0 {
        return Ok(Value::UNDEFINED);
    }
    let first = atom_objects::array_get(&rt.heap, this, 0).unwrap_or(Value::UNDEFINED);
    for index in 1..length {
        let value = atom_objects::array_get(&rt.heap, this, index).unwrap_or(Value::EMPTY);
        if value.is_empty() {
            atom_objects::array_delete(&mut rt.heap, this, index - 1)?;
        } else {
            atom_objects::array_set(&mut rt.heap, this, index - 1, value)?;
        }
    }
    atom_objects::array_delete(&mut rt.heap, this, length - 1)?;
    atom_objects::array_set_length(&mut rt.heap, this, length - 1)?;
    Ok(first)
}

fn array_unshift(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !rt.is_array(this) {
        return Err(RuntimeError::TypeError(
            "Array.prototype.unshift exige array".to_string(),
        ));
    }
    let length = array_length_arg(rt, this)?;
    let count = args.len() as u32;
    let guard = rt.roots.pin(this);
    let args_guard: Vec<_> = args.iter().map(|value| rt.roots.pin(*value)).collect();
    for index in (0..length).rev() {
        let value = atom_objects::array_get(&rt.heap, this, index).unwrap_or(Value::EMPTY);
        if value.is_empty() {
            atom_objects::array_delete(&mut rt.heap, this, index + count)?;
        } else {
            atom_objects::array_set(&mut rt.heap, this, index + count, value)?;
        }
    }
    for (index, value) in args.iter().enumerate() {
        atom_objects::array_set(&mut rt.heap, this, index as u32, *value)?;
    }
    drop(args_guard);
    drop(guard);
    Ok(Value::from_f64(f64::from(length + count)))
}

fn array_join(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    separator: Value,
) -> Result<Value, RuntimeError> {
    let length = array_length_arg(rt, this)?;
    let separator_units = if separator.is_undefined() {
        vec![u16::from(b',')]
    } else {
        let text = rt.coerce_string(separator)?;
        rt.units(text)?
    };
    let mut out: Vec<u16> = Vec::new();
    for index in 0..length {
        if index > 0 {
            out.extend_from_slice(&separator_units);
        }
        let value = atom_objects::array_get(&rt.heap, this, index);
        let Some(value) = value else { continue };
        if value.is_undefined() || value.is_null() {
            continue;
        }
        if rt.is_array(value) {
            let inner = array_join(rt, value, Value::UNDEFINED)?;
            let inner_units = rt.units(inner)?;
            out.extend_from_slice(&inner_units);
            continue;
        }
        let text = rt.coerce_string(value)?;
        out.extend_from_slice(&rt.units(text)?);
    }
    rt.alloc_units(&out)
}

fn array_slice(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    start_value: Value,
    end_value: Value,
) -> Result<Value, RuntimeError> {
    let length = array_length_arg(rt, this)? as i64;
    let relative = |rt: &mut crate::runtime::Runtime,
                    value: Value,
                    default: i64|
     -> Result<i64, RuntimeError> {
        if value.is_undefined() {
            return Ok(default);
        }
        let number = rt.coerce_number(value)?;
        if number.is_nan() {
            return Ok(0);
        }
        let int = number.trunc() as i64;
        Ok(if int < 0 {
            (length + int).max(0)
        } else {
            int.min(length)
        })
    };
    let start = relative(rt, start_value, 0)?;
    let end = relative(rt, end_value, length)?;
    let result = alloc_array_value(rt)?;
    let guard = rt.roots.pin(result);
    let guard2 = rt.roots.pin(this);
    for (out_index, index) in (start..end).enumerate() {
        let value =
            atom_objects::array_get(&rt.heap, this, index as u32).unwrap_or(Value::UNDEFINED);
        atom_objects::array_set(&mut rt.heap, result, out_index as u32, value)?;
    }
    drop(guard2);
    drop(guard);
    Ok(result)
}

fn array_index_of(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    search: Value,
    includes: bool,
) -> Result<Value, RuntimeError> {
    let length = array_length_arg(rt, this)?;
    let search_guard = rt.roots.pin(search);
    let this_guard = rt.roots.pin(this);
    for index in 0..length {
        let Some(value) = atom_objects::array_get(&rt.heap, this, index) else {
            continue;
        };
        let equal = if includes {
            crate::ops::same_value_zero(rt, value, search)
        } else {
            crate::ops::strict_equal(rt, value, search)
        };
        if equal {
            drop(this_guard);
            drop(search_guard);
            return Ok(Value::from_f64(if includes {
                1.0
            } else {
                f64::from(index)
            }));
        }
    }
    drop(this_guard);
    drop(search_guard);
    if includes {
        Ok(Value::FALSE)
    } else {
        Ok(Value::from_i32(-1))
    }
}

fn array_reverse(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    if !rt.is_array(this) {
        return Err(RuntimeError::TypeError(
            "Array.prototype.reverse exige array".to_string(),
        ));
    }
    let length = array_length_arg(rt, this)? as usize;
    let snapshot: Vec<Option<Value>> = (0..length)
        .map(|index| atom_objects::array_get(&rt.heap, this, index as u32))
        .collect();
    let guard = rt.roots.pin(this);
    let value_guards: Vec<_> = snapshot
        .iter()
        .flatten()
        .map(|value| rt.roots.pin(*value))
        .collect();
    for (index, value) in snapshot.into_iter().enumerate() {
        let target = (length - 1 - index) as u32;
        match value {
            Some(value) => atom_objects::array_set(&mut rt.heap, this, target, value)?,
            None => {
                atom_objects::array_delete(&mut rt.heap, this, target)?;
            }
        }
    }
    drop(value_guards);
    drop(guard);
    Ok(this)
}

fn array_concat(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let result = alloc_array_value(rt)?;
    let guard = rt.roots.pin(result);
    let mut sources = vec![this];
    sources.extend_from_slice(args);
    let mut index = 0u32;
    for source in sources {
        if rt.is_array(source) {
            let length = array_length_arg(rt, source)?;
            let item = rt.roots.pin(source);
            for item_index in 0..length {
                let value = atom_objects::array_get(&rt.heap, source, item_index)
                    .unwrap_or(Value::UNDEFINED);
                atom_objects::array_set(&mut rt.heap, result, index, value)?;
                index += 1;
            }
            drop(item);
        } else {
            atom_objects::array_set(&mut rt.heap, result, index, source)?;
            index += 1;
        }
    }
    drop(guard);
    Ok(result)
}

fn error_to_string(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    let name_key = PropertyKey::from_utf8("name");
    let message_key = PropertyKey::from_utf8("message");
    let name = match get_property(rt, this, &name_key) {
        PropertyLookup::Data(value) if !value.is_undefined() => {
            let text = rt.coerce_string(value)?;
            rt.units(text)?
        }
        _ => "Error".encode_utf16().collect(),
    };
    let message = match get_property(rt, this, &message_key) {
        PropertyLookup::Data(value) if !value.is_undefined() => {
            let text = rt.coerce_string(value)?;
            rt.units(text)?
        }
        _ => Vec::new(),
    };
    let mut out = name;
    if !message.is_empty() {
        out.extend(": ".encode_utf16());
        out.extend(message);
    }
    rt.alloc_units(&out)
}

fn function_call(
    interp: &mut Interpreter,
    this: Value,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let new_this = arg(args, 0);
    let call_args: Vec<Value> = args.iter().skip(1).copied().collect();
    interp.invoke_callable(this, new_this, &call_args, false)
}

fn function_apply(
    interp: &mut Interpreter,
    this: Value,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let new_this = arg(args, 0);
    let arguments = arg(args, 1);
    let mut call_args = Vec::new();
    if !arguments.is_undefined() && !arguments.is_null() {
        let rt = interp.runtime_mut();
        let length = array_length_arg(rt, arguments)?;
        for index in 0..length {
            call_args.push(
                atom_objects::array_get(&rt.heap, arguments, index).unwrap_or(Value::UNDEFINED),
            );
        }
    }
    interp.invoke_callable(this, new_this, &call_args, false)
}

fn string_case(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    upper: bool,
) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let text = String::from_utf16_lossy(&units);
    let converted = if upper {
        text.to_uppercase()
    } else {
        text.to_lowercase()
    };
    rt.alloc_text(&converted)
}

fn string_units_of(
    rt: &mut crate::runtime::Runtime,
    this: Value,
) -> Result<Vec<u16>, RuntimeError> {
    let text = rs_to_value(rt, this)?;
    rt.units(text)
}

fn string_char_at(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    index_value: Value,
) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let number = rt.coerce_number(index_value)?;
    let index = if number.is_nan() {
        0
    } else {
        number.trunc() as i64
    };
    if index < 0 || index as usize >= units.len() {
        return rt.alloc_text("");
    }
    rt.alloc_units(&[units[index as usize]])
}

fn string_char_code_at(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    index_value: Value,
) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let number = rt.coerce_number(index_value)?;
    let index = if number.is_nan() {
        0
    } else {
        number.trunc() as i64
    };
    if index < 0 || index as usize >= units.len() {
        return Ok(Value::from_f64(f64::NAN));
    }
    Ok(Value::from_f64(f64::from(units[index as usize])))
}

fn string_slice(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    start_value: Value,
    end_value: Value,
) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let length = units.len() as i64;
    let clamp = |rt: &mut crate::runtime::Runtime,
                 value: Value,
                 default: i64|
     -> Result<i64, RuntimeError> {
        if value.is_undefined() {
            return Ok(default);
        }
        let number = rt.coerce_number(value)?;
        if number.is_nan() {
            return Ok(0);
        }
        let int = number.trunc() as i64;
        Ok(if int < 0 {
            (length + int).max(0)
        } else {
            int.min(length)
        })
    };
    let start = clamp(rt, start_value, 0)? as usize;
    let end = clamp(rt, end_value, length)? as usize;
    if start >= end {
        return rt.alloc_text("");
    }
    rt.alloc_units(&units[start..end])
}

fn string_index_of(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    search: Value,
    position: Value,
) -> Result<Value, RuntimeError> {
    let haystack = string_units_of(rt, this)?;
    let search_text = rt.coerce_string(search)?;
    let needle = rt.units(search_text)?;
    let pos = if position.is_undefined() {
        0
    } else {
        let number = rt.coerce_number(position)?;
        if number.is_nan() || number < 0.0 {
            0usize
        } else {
            number.trunc() as usize
        }
    };
    if needle.is_empty() {
        return Ok(Value::from_f64(f64::from(pos.min(haystack.len()) as u32)));
    }
    if pos > haystack.len() || needle.len() > haystack.len() {
        return Ok(Value::from_i32(-1));
    }
    for index in pos..=(haystack.len() - needle.len()) {
        if haystack[index..index + needle.len()] == needle[..] {
            return Ok(Value::from_f64(f64::from(index as u32)));
        }
    }
    Ok(Value::from_i32(-1))
}

fn string_includes(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    search: Value,
    position: Value,
) -> Result<Value, RuntimeError> {
    let index = string_index_of(rt, this, search, position)?;
    Ok(Value::from_bool(
        index.as_f64().map(|n| n >= 0.0).unwrap_or(false),
    ))
}

fn string_starts_ends(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    search: Value,
    position: Value,
    starts: bool,
) -> Result<Value, RuntimeError> {
    let haystack = string_units_of(rt, this)?;
    let search_text = rt.coerce_string(search)?;
    let needle = rt.units(search_text)?;
    let len = haystack.len();
    if starts {
        let pos = if position.is_undefined() {
            0usize
        } else {
            let number = rt.coerce_number(position)?;
            if number.is_nan() || number < 0.0 {
                0
            } else {
                (number.trunc() as usize).min(len)
            }
        };
        if pos + needle.len() > len {
            return Ok(Value::FALSE);
        }
        Ok(Value::from_bool(
            haystack[pos..pos + needle.len()] == needle[..],
        ))
    } else {
        let end = if position.is_undefined() {
            len
        } else {
            let number = rt.coerce_number(position)?;
            if number.is_nan() || number < 0.0 {
                0
            } else {
                (number.trunc() as usize).min(len)
            }
        };
        if needle.len() > end {
            return Ok(Value::FALSE);
        }
        Ok(Value::from_bool(
            haystack[end - needle.len()..end] == needle[..],
        ))
    }
}

fn string_trim(rt: &mut crate::runtime::Runtime, this: Value) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let is_space = |unit: u16| matches!(unit, 0x0009..=0x000D | 0x0020 | 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF);
    let mut start = 0;
    let mut end = units.len();
    while start < end && is_space(units[start]) {
        start += 1;
    }
    while end > start && is_space(units[end - 1]) {
        end -= 1;
    }
    rt.alloc_units(&units[start..end])
}

fn string_repeat(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    count_value: Value,
) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let number = rt.coerce_number(count_value)?;
    if number.is_nan() || number < 0.0 || !number.is_finite() {
        return Err(RuntimeError::RangeError(
            "contagem inválida em repeat".to_string(),
        ));
    }
    let count = number.trunc() as usize;
    if units.len().saturating_mul(count) > (1 << 24) {
        return Err(RuntimeError::RangeError("string muito grande".to_string()));
    }
    let mut out = Vec::with_capacity(units.len() * count);
    for _ in 0..count {
        out.extend_from_slice(&units);
    }
    rt.alloc_units(&out)
}

fn string_split(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    separator: Value,
    limit_value: Value,
) -> Result<Value, RuntimeError> {
    let units = string_units_of(rt, this)?;
    let result = alloc_array_value(rt)?;
    let guard = rt.roots.pin(result);
    let limit = if limit_value.is_undefined() {
        u32::MAX
    } else {
        let number = rt.coerce_number(limit_value)?;
        if number.is_nan() || number <= 0.0 {
            0
        } else {
            number.trunc() as u32
        }
    };
    if limit == 0 {
        drop(guard);
        return Ok(result);
    }
    if separator.is_undefined() {
        let value = rt.alloc_units(&units)?;
        atom_objects::array_set(&mut rt.heap, result, 0, value)?;
        drop(guard);
        return Ok(result);
    }
    let separator_text = rt.coerce_string(separator)?;
    let sep = rt.units(separator_text)?;
    let mut parts: Vec<Vec<u16>> = Vec::new();
    if sep.is_empty() {
        for unit in &units {
            parts.push(vec![*unit]);
        }
    } else {
        let mut start = 0usize;
        let mut cursor = 0usize;
        while cursor + sep.len() <= units.len() {
            if units[cursor..cursor + sep.len()] == sep[..] {
                parts.push(units[start..cursor].to_vec());
                start = cursor + sep.len();
                cursor = start;
            } else {
                cursor += 1;
            }
        }
        parts.push(units[start..].to_vec());
    }
    for (index, part) in parts.iter().take(limit as usize).enumerate() {
        let value = rt.alloc_units(part)?;
        atom_objects::array_set(&mut rt.heap, result, index as u32, value)?;
    }
    drop(guard);
    Ok(result)
}

fn number_to_string(
    rt: &mut crate::runtime::Runtime,
    this: Value,
    radix_value: Value,
) -> Result<Value, RuntimeError> {
    if !this.is_number() {
        return Err(RuntimeError::TypeError(
            "Number.prototype.toString exige número".to_string(),
        ));
    }
    let number = this.as_f64().unwrap_or(f64::NAN);
    let radix = if radix_value.is_undefined() {
        10
    } else {
        let r = rt.coerce_number(radix_value)?;
        if r.is_nan() { 10 } else { r.trunc() as i32 }
    };
    if radix == 10 {
        let text = crate::number::number_to_string(number);
        return rt.alloc_text(&text);
    }
    if !(2..=36).contains(&radix) {
        return Err(RuntimeError::RangeError("radix fora da faixa".to_string()));
    }
    if number.is_nan() {
        return rt.alloc_text("NaN");
    }
    if number.is_infinite() {
        return rt.alloc_text(if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        });
    }
    let negative = number < 0.0;
    let mut int = number.abs().trunc();
    let digits = "0123456789abcdefghijklmnopqrstuvwxyz".as_bytes();
    let mut out = Vec::new();
    if int == 0.0 {
        out.push(b'0');
    }
    while int >= 1.0 {
        let remainder = (int % f64::from(radix)) as usize;
        out.push(digits[remainder]);
        int = (int / f64::from(radix)).floor();
    }
    if negative {
        out.push(b'-');
    }
    out.reverse();
    let text = String::from_utf8(out).unwrap_or_default();
    rt.alloc_text(&text)
}
