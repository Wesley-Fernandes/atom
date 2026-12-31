//! Fixtures de BC-11 (módulos ES) e BC-12 (sloppy, eval, Function, with).

use atom_compiler::{compile_expression, compile_script};
use atom_value::Value;

use crate::RuntimeError;
use crate::interp::Interpreter;

#[allow(dead_code)]
fn eval_text(source: &str) -> String {
    let mut interpreter = Interpreter::new();
    let function = compile_expression(source).unwrap_or_else(|e| panic!("compila `{source}`: {e}"));
    let value = interpreter
        .run(function)
        .unwrap_or_else(|error| panic!("falha em `{source}`: {error}"));
    let text = interpreter
        .runtime_mut()
        .coerce_string(value)
        .expect("string");
    interpreter.runtime_mut().string_text(text).expect("texto")
}

fn eval_number(source: &str) -> f64 {
    let mut interpreter = Interpreter::new();
    let function = compile_expression(source).unwrap_or_else(|e| panic!("compila `{source}`: {e}"));
    let value = interpreter
        .run(function)
        .unwrap_or_else(|error| panic!("falha em `{source}`: {error}"));
    interpreter
        .runtime_mut()
        .coerce_number(value)
        .expect("número")
}

fn export_prop(interpreter: &mut Interpreter, exports: Value, name: &str) -> String {
    let key = atom_objects::PropertyKey::from_utf8(name);
    let value = match crate::object::get_property(&mut interpreter.runtime, exports, &key) {
        crate::object::PropertyLookup::Data(value) => value,
        _ => Value::UNDEFINED,
    };
    let value_guard = interpreter.runtime.roots.pin(value);
    let string = interpreter
        .runtime
        .coerce_string(value)
        .unwrap_or(Value::UNDEFINED);
    let text = interpreter.runtime.string_text(string).unwrap_or_default();
    drop(value_guard);
    text
}

#[test]
fn sloppy_eval_and_function() {
    assert_eq!(eval_number("eval('1 + 2')"), 3.0);
    assert_eq!(
        eval_number("(function(){ let x = 1; eval('x = 5'); return x; })()"),
        5.0
    );
    assert_eq!(
        eval_number(
            "(function(){ let f = Function('a', 'b', 'return a + b'); return f(2, 3); })()"
        ),
        5.0
    );
    assert_eq!(
        eval_number("(function(){ let f = new Function('return 7'); return f(); })()"),
        7.0
    );
    assert_eq!(
        eval_number("(function(){ let o = { x: 4 }; with (o) { x += 2; } return o.x; })()"),
        6.0
    );
    assert_eq!(
        eval_number("(function(){ undeclaredGlobal = 9; return undeclaredGlobal; })()"),
        9.0
    );
    assert_eq!(
        eval_number("(function(){ return this === globalThis ? 1 : 0; })()"),
        1.0
    );
}

#[test]
fn modules_import_export_and_cycles() {
    let mut interpreter = Interpreter::new();
    interpreter
        .register_module(
            "./a.js",
            "import { b } from './b.js'; export const a = 2; export default a + b;",
        )
        .unwrap();
    interpreter
        .register_module("./b.js", "import { a } from './a.js'; export const b = 3;")
        .unwrap();
    let namespace = interpreter.run_module("./a.js").unwrap();
    assert_eq!(export_prop(&mut interpreter, namespace, "a"), "2");
    assert_eq!(export_prop(&mut interpreter, namespace, "default"), "5");

    let mut interpreter = Interpreter::new();
    interpreter
        .register_module(
            "./main.js",
            "import { x, twice } from './lib.js'; import * as ns from './lib.js'; import def from './def.js'; export const result = twice(x) + ns.x + def;",
        )
        .unwrap();
    interpreter
        .register_module(
            "./lib.js",
            "export const x = 4; export function twice(n) { return n * 2; }",
        )
        .unwrap();
    interpreter
        .register_module("./def.js", "export default 10;")
        .unwrap();
    let namespace = interpreter.run_module("./main.js").unwrap();
    assert_eq!(export_prop(&mut interpreter, namespace, "result"), "22");
}

#[test]
fn script_run_still_works() {
    let info = compile_script("let x = 2; x * 3;").unwrap();
    let mut interpreter = Interpreter::new();
    let value = interpreter.run(info).unwrap();
    let number = interpreter.runtime_mut().coerce_number(value).unwrap();
    let _ = number;
}

fn run_script_source(interpreter: &mut Interpreter, source: &str) -> Result<Value, RuntimeError> {
    let info = compile_script(source).unwrap_or_else(|e| panic!("compila `{source}`: {e}"));
    interpreter.run(info)
}

fn eval_expr_result(interpreter: &mut Interpreter, source: &str) -> Result<Value, RuntimeError> {
    let info = compile_expression(source).unwrap_or_else(|e| panic!("compila `{source}`: {e}"));
    interpreter.run(info)
}

fn number_of(interpreter: &mut Interpreter, value: Value) -> f64 {
    interpreter
        .runtime_mut()
        .coerce_number(value)
        .expect("numero")
}

/// Prepara `readTarget()` e a propriedade global `TARGET = 1`, aquece o cache
/// de resolução de nomes e devolve o interpretador pronto para o caso do teste.
fn warm_global_load_cache(interpreter: &mut Interpreter) {
    run_script_source(
        interpreter,
        "function readTarget() { return TARGET; } globalThis.TARGET = 1;",
    )
    .unwrap();
    run_script_source(interpreter, "for (var i = 0; i < 50; i++) readTarget();").unwrap();
    let value = eval_expr_result(interpreter, "readTarget()").unwrap();
    assert_eq!(
        number_of(interpreter, value),
        1.0,
        "leitura global aquecida"
    );
    assert!(
        interpreter.ic_table().global_hits > 0,
        "o cache de nomes globais precisa ser aquecido"
    );
}

#[test]
fn global_load_name_cache_sees_reassignment() {
    let mut interpreter = Interpreter::new();
    warm_global_load_cache(&mut interpreter);
    run_script_source(&mut interpreter, "TARGET = 7;").unwrap();
    let value = eval_expr_result(&mut interpreter, "readTarget()").unwrap();
    assert_eq!(number_of(&mut interpreter, value), 7.0);
    let value = eval_expr_result(
        &mut interpreter,
        "(function(){ var s = 0; for (var j = 0; j < 10; j++) s += readTarget(); return s; })()",
    )
    .unwrap();
    assert_eq!(number_of(&mut interpreter, value), 70.0);
}

#[test]
fn global_load_name_cache_is_invalidated_by_delete() {
    let mut interpreter = Interpreter::new();
    warm_global_load_cache(&mut interpreter);
    run_script_source(&mut interpreter, "delete globalThis.TARGET;").unwrap();
    let error = eval_expr_result(&mut interpreter, "readTarget()").unwrap_err();
    assert!(
        matches!(&error, RuntimeError::ReferenceError(_))
            || matches!(&error, RuntimeError::Uncaught { name, .. } if name == "ReferenceError"),
        "erro inesperado: {error:?}"
    );
}

#[test]
fn global_load_name_cache_is_invalidated_by_getter_redefinition() {
    let mut interpreter = Interpreter::new();
    warm_global_load_cache(&mut interpreter);
    let key = atom_objects::PropertyKey::from_utf8("TARGET");
    let getter = eval_expr_result(&mut interpreter, "(function(){ return 11; })").unwrap();
    let global = interpreter.runtime.global_object;
    crate::object::define_accessor(&mut interpreter.runtime, global, &key, Some(getter), None)
        .unwrap();
    let value = eval_expr_result(&mut interpreter, "readTarget()").unwrap();
    assert_eq!(number_of(&mut interpreter, value), 11.0);
    let getter = eval_expr_result(&mut interpreter, "(function(){ return 13; })").unwrap();
    let global = interpreter.runtime.global_object;
    crate::object::define_accessor(&mut interpreter.runtime, global, &key, Some(getter), None)
        .unwrap();
    let value = eval_expr_result(&mut interpreter, "readTarget()").unwrap();
    assert_eq!(number_of(&mut interpreter, value), 13.0);
}

#[test]
fn jit_name_cache_sees_global_binding_reassignment() {
    let mut interpreter = Interpreter::new();
    run_script_source(
        &mut interpreter,
        "let value = 1; function readValue() { return value; }",
    )
    .unwrap();
    let value = eval_expr_result(&mut interpreter, "readValue()").unwrap();
    assert_eq!(number_of(&mut interpreter, value), 1.0);
    run_script_source(
        &mut interpreter,
        "for (var i = 0; i < 20; i++) readValue();",
    )
    .unwrap();
    assert!(
        interpreter.jit_stats().executed > 0,
        "o teste precisa executar pelo JIT: {:?}",
        interpreter.jit_stats()
    );
    run_script_source(&mut interpreter, "value = 2;").unwrap();
    let value = eval_expr_result(&mut interpreter, "readValue()").unwrap();
    assert_eq!(number_of(&mut interpreter, value), 2.0);

    run_script_source(&mut interpreter, "value = 'primeiro';").unwrap();
    let value = eval_expr_result(&mut interpreter, "readValue()").unwrap();
    let text = text_of(&mut interpreter, value);
    assert_eq!(text, "primeiro");
    run_script_source(
        &mut interpreter,
        "var junk = []; for (var k = 0; k < 100; k++) junk.push('x' + k); value = 'segundo'; junk = null;",
    )
    .unwrap();
    let value = eval_expr_result(&mut interpreter, "readValue()").unwrap();
    let text = text_of(&mut interpreter, value);
    assert_eq!(text, "segundo");
}

fn text_of(interpreter: &mut Interpreter, value: Value) -> String {
    let text = interpreter
        .runtime_mut()
        .coerce_string(value)
        .expect("string");
    interpreter
        .runtime_mut()
        .string_text(text)
        .expect("texto")
}

#[test]
fn global_load_name_cache_is_invalidated_by_lexical_shadowing() {
    let mut interpreter = Interpreter::new();
    warm_global_load_cache(&mut interpreter);
    let units: Vec<u16> = "TARGET".encode_utf16().collect();
    let global_env = interpreter.runtime.global_env.expect("ambiente global");
    crate::env::declare_binding(
        interpreter.runtime_mut(),
        global_env,
        &units,
        true,
        true,
        Value::from_f64(42.0),
    )
    .unwrap();
    let value = eval_expr_result(&mut interpreter, "readTarget()").unwrap();
    assert_eq!(number_of(&mut interpreter, value), 42.0);
}

#[test]
fn function_lazy_properties_materialize_on_access() {
    let mut interpreter = Interpreter::new();
    atom_builtins::install(&mut interpreter).expect("biblioteca padrão");
    run_script_source(
        &mut interpreter,
        r#"
        function f(a, b) { return a + b; }
        var arrow = (x) => x;
        var before = Object.getOwnPropertyNames(f).join(",");
        var descName = Object.getOwnPropertyDescriptor(f, "name");
        var descLength = Object.getOwnPropertyDescriptor(f, "length");
        var proto = f.prototype;
        var protoOk = proto.constructor === f;
        var protoStable = f.prototype === proto;
        delete f.length;
        var afterDelete = f.length;
        var stillOwn = Object.prototype.hasOwnProperty.call(f, "length");
        f.name = "outro";
        var reassigned = f.name;
        var keys = Object.getOwnPropertyNames(f).join(",");
        var out = [before, descName.value, descName.writable, descName.enumerable,
         descName.configurable, descLength.value, protoOk, protoStable,
         afterDelete, stillOwn, reassigned, keys,
         Object.getOwnPropertyNames(arrow).join(","), typeof arrow.prototype].join("|");
        "#,
    )
    .unwrap();
    let value = eval_expr_result(&mut interpreter, "out").unwrap();
    assert_eq!(
        text_of(&mut interpreter, value),
        "name,length,prototype|f|true|true|true|2|true|true||false|outro|name,prototype|name,length|undefined"
    );

    run_script_source(
        &mut interpreter,
        r#"
        function g() {}
        var deleted = delete g.length;
        var hasOwnAfter = Object.prototype.hasOwnProperty.call(g, "length");
        var namesAfter = Object.getOwnPropertyNames(g).join(",");
        function h() {}
        h.x = 1;
        function C(a) { this.a = a; }
        var c = new C(5);
        var out = [deleted, g.length, hasOwnAfter, namesAfter,
         Object.getOwnPropertyNames(h).join(","), c.a, c instanceof C].join("|");
        "#,
    )
    .unwrap();
    let value = eval_expr_result(&mut interpreter, "out").unwrap();
    assert_eq!(
        text_of(&mut interpreter, value),
        "true||false|name,prototype|name,length,prototype,x|5|true"
    );
}

#[test]
fn strings_rope_indexing_comparison_and_property_keys() {
    let mut interpreter = Interpreter::new();
    atom_builtins::install(&mut interpreter).expect("biblioteca padrão");
    run_script_source(
        &mut interpreter,
        r#"
        var parts = "ab" + "çd" + "Āe";
        var first = parts[0];
        var third = parts[2];
        var nonLatin = parts[4];
        var length = parts.length;
        var equal = parts === "abçdĀe";
        var order = parts < "abçdĀf" ? "lt" : "ge";
        var key = "k" + parts;
        var obj = {};
        obj[key] = 42;
        var hashed = obj["kabçdĀe"];
        var deep = "";
        for (var i = 0; i < 4000; i++) deep = deep + "x";
        var deepLen = deep.length;
        var deepEdge = deep[0] + deep[3999];
        var iter = "";
        for (var ch of "aç") iter = iter + ch;
        var out = [first, third, nonLatin, length, equal, order, hashed,
         deepLen, deepEdge, iter === "aç"].join("|");
        "#,
    )
    .unwrap();
    let value = eval_expr_result(&mut interpreter, "out").unwrap();
    assert_eq!(
        text_of(&mut interpreter, value),
        "a|ç|Ā|6|true|lt|42|4000|xx|true"
    );
}
