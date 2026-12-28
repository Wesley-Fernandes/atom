//! Fixtures de BC-06 a BC-08 (exceções, classes, destructuring e templates).

use atom_compiler::compile_expression;

use crate::interp::Interpreter;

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

#[test]
fn finally_return_and_stack() {
    assert_eq!(
        eval_number("(function(){ try { return 1; } finally { return 2; } })()"),
        2.0
    );
    assert_eq!(
        eval_number("(function(){ try { return 1; } finally { } })()"),
        1.0
    );
    let function = compile_expression("(function(){ throw new Error('boom'); })()").unwrap();
    let mut interpreter = Interpreter::new();
    let error = interpreter.run(function).expect_err("erro");
    assert!(
        matches!(error, crate::RuntimeError::Uncaught { ref name, ref message, .. } if name == "Error" && message == "boom")
    );
    let text = error.to_string();
    assert!(text.contains("Error: boom"));
}

#[test]
fn classes_basic_and_super() {
    assert_eq!(
        eval_number(
            "(function(){ class A { constructor(x){ this.x = x; } getX(){ return this.x; } } return new A(4).getX(); })()"
        ),
        4.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { m(){ return 1; } } class B extends A { m(){ return super.m() + 10; } } return new B().m(); })()"
        ),
        11.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { m(){ return 1; } } class B extends A { m(){ const call = () => super.m(); return call() + 10; } } return new B().m(); })()"
        ),
        11.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { m(){ return 7; } } class B extends A { constructor(){ super(); const call = () => super.m(); this.value = call(); } } return new B().value; })()"
        ),
        7.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { constructor(x){ this.x = x; } m(){ return this.x + 1; } } class B extends A { constructor(x){ super(x * 2); } m(){ return super.m() + 10; } } return new B(3).m(); })()"
        ),
        17.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { get v(){ return 7; } set v(x){ this._v = x; } } let a = new A(); a.v = 3; return a.v + a._v; })()"
        ),
        10.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { x = 5; static s = 6; } let a = new A(); return a.x + A.s; })()"
        ),
        11.0
    );
    assert_eq!(
        eval_number(
            "(function(){ class A { #x = 9; get(){ return this.#x; } } return new A().get(); })()"
        ),
        9.0
    );
}

#[test]
fn named_class_expression_is_available_inside_its_methods() {
    assert_eq!(
        eval_number(
            "(function(){ const Serializer = class NamedSerializer { constructor(state){ this.state = state; } static restoreFromState(state){ return new NamedSerializer(state); } }; return Serializer.restoreFromState(42).state; })()"
        ),
        42.0
    );
}

#[test]
fn destructuring_templates_optional() {
    assert_eq!(
        eval_number("(function(){ let { a, b = 5 } = { a: 1 }; return a + b; })()"),
        6.0
    );
    assert_eq!(
        eval_number("(function(){ let [x, y] = [1, 2]; return x + y; })()"),
        3.0
    );
    assert_eq!(
        eval_number(
            "(function(){ let { a, ...rest } = { a: 1, b: 2, c: 3 }; return rest.b + rest.c; })()"
        ),
        5.0
    );
    assert_eq!(
        eval_number(
            "(function(){ const type = 'a'; const { [type]: value, ...rest } = { a: 1, b: 2 }; return value + rest.b + (rest.a === undefined ? 10 : 0); })()"
        ),
        13.0
    );
    assert_eq!(
        eval_number(
            "(function(){ let type = 'a', value, rest; ({ [type]: value, ...rest } = { a: 1, b: 2 }); return value + rest.b + (rest.a === undefined ? 10 : 0); })()"
        ),
        13.0
    );
    assert_eq!(
        eval_number(
            "(function(){ let a = [1, 2, 3]; let [first, ...more] = a; return first + more.length; })()"
        ),
        3.0
    );
    assert_eq!(eval_text("`x${1 + 2}y`"), "x3y");
    assert_eq!(
        eval_number("(function(){ let o = { a: { b: 2 } }; return o?.a?.b; })()"),
        2.0
    );
    assert_eq!(
        eval_text("(function(){ let o = {}; return o.a?.b; })()"),
        "undefined"
    );
}
