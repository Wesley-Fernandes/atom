//! Fixtures de BC-11 (módulos ES) e BC-12 (sloppy, eval, Function, with).

use atom_compiler::{compile_expression, compile_script};
use atom_value::Value;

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
