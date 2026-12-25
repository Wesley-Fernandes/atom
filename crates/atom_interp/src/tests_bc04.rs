//! Fixtures de BC-04 e BC-05 (escopos, funções, objetos, arrays e `new`).

use atom_compiler::compile_expression;
use atom_value::Value;

use crate::interp::Interpreter;

fn eval_number(source: &str) -> f64 {
    let mut interpreter = Interpreter::new();
    let function = compile_expression(source).expect("compila");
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
    let function = compile_expression(source).expect("compila");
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
fn scopes_and_closures() {
    assert_eq!(
        eval_number("(function(){ let x = 1; { let x = 2; x = 3; } return x; })()"),
        1.0
    );
    assert_eq!(
        eval_number(
            "(function(){ let x = 1; let inc = function(){ x += 1; return x; }; inc(); return inc(); })()"
        ),
        3.0
    );
    assert_eq!(
        eval_number("(function(){ let x = 1; let f = () => x + 2; x = 5; return f(); })()"),
        7.0
    );
    assert_eq!(eval_number("(function(a, b){ return a + b; })(2, 5)"), 7.0);
}

#[test]
fn function_properties_and_arguments() {
    assert_eq!(
        eval_number(
            "(function(a, b){ return arguments.length + arguments[0] + arguments[1]; })(2, 5)"
        ),
        9.0
    );
    assert_eq!(
        eval_text("(function somar(a, b){ return somar.name; })()"),
        "somar"
    );
    assert_eq!(
        eval_number("(function(a, b, c){ return arguments.length; }).length"),
        3.0
    );
}

#[test]
fn objects_arrays_and_prototypes() {
    assert_eq!(
        eval_number("(function(){ var o = { a: 1, b: 2 }; return o.a + o.b; })()"),
        3.0
    );
    assert_eq!(
        eval_number("(function(){ var a = [1, 2, 3]; a.push(4); return a.length; })()"),
        4.0
    );
    assert_eq!(
        eval_text("(function(){ var a = [1, 2, 3]; return a.join('-'); })()"),
        "1-2-3"
    );
    assert_eq!(
        eval_number("(function(){ var o = {}; o.x = 5; return 'x' in o ? o.x : 0; })()"),
        5.0
    );
    assert_eq!(
        eval_number("(function(){ var a = [1, 2, 3]; return a[1]; })()"),
        2.0
    );
    assert_eq!(eval_text("typeof 1"), "number");
}

#[test]
fn constructors_and_this() {
    assert_eq!(
        eval_number(
            "(function(){ function Ponto(x, y){ this.x = x; this.y = y; } Ponto.prototype.soma = function(){ return this.x + this.y; }; var p = new Ponto(2, 3); return p.soma(); })()"
        ),
        5.0
    );
    assert_eq!(
        eval_number(
            "(function(){ function F(){ this.a = 1; return { a: 7 }; } return new F().a; })()"
        ),
        7.0
    );
    assert_eq!(
        eval_number("(function(){ function F(){ this.a = 1; return 9; } return new F().a; })()"),
        1.0
    );
    assert_eq!(
        eval_number("(function(){ function F(){ return 1; } return F.call(null); })()"),
        1.0
    );
}

#[test]
fn exceptions_try_catch_finally() {
    assert_eq!(
        eval_number("(function(){ try { throw 42; } catch (e) { return e; } })()"),
        42.0
    );
    assert_eq!(
        eval_number(
            "(function(){ let log = []; try { throw 1; } catch (e) { log.push('c'); } finally { log.push('f'); } return log.join('').length; })()"
        ),
        2.0
    );
    assert_eq!(
        eval_text(
            "(function(){ try { throw new TypeError('x'); } catch (e) { return e.name; } })()"
        ),
        "TypeError"
    );
}

#[test]
fn recursion_and_stack_limit() {
    assert_eq!(
        eval_number("(function fact(n){ return n <= 1 ? 1 : n * fact(n - 1); })(6)"),
        720.0
    );
    let function = compile_expression("(function f(){ return f(); })()").expect("compila");
    let mut interpreter = Interpreter::new();
    let error = interpreter.run(function).expect_err("recursão infinita");
    assert!(matches!(
        error,
        crate::RuntimeError::StackOverflow | crate::RuntimeError::Uncaught { .. }
    ));
}

#[test]
fn unused_value_helper() {
    let _ = Value::UNDEFINED;
}
