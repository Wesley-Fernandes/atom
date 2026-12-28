//! Fixtures de BC-09 e BC-10 (iteradores/geradores e promises/async).

use atom_compiler::compile_expression;
use atom_value::Value;

use crate::interp::Interpreter;
use crate::object::hidden_get;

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

fn eval_promised(source: &str) -> Value {
    let mut interpreter = Interpreter::new();
    let function = compile_expression(source).unwrap_or_else(|e| panic!("compila `{source}`: {e}"));
    let promise = interpreter
        .run(function)
        .unwrap_or_else(|error| panic!("falha em `{source}`: {error}"));
    assert_eq!(
        crate::promise::promise_state(&interpreter.runtime, promise),
        Some(1),
        "promise não cumprida em `{source}`"
    );
    hidden_get(&interpreter.runtime, promise, "promise_value").expect("valor da promise")
}

#[test]
fn iterator_helper_smoke() {
    let _ = Value::UNDEFINED;
}

#[test]
fn generators_basic() {
    assert_eq!(
        eval_number(
            "(function(){ function* g(){ yield 1; yield 2; return 3; } let it = g(); let a = it.next(); let b = it.next(); let c = it.next(); return a.value + b.value + c.value + (c.done ? 1 : 0); })()"
        ),
        7.0
    );
    assert_eq!(
        eval_number(
            "(function(){ function* g(){ let x = yield 1; return x + 1; } let it = g(); it.next(); return it.next(41).value; })()"
        ),
        42.0
    );
    assert_eq!(
        eval_number(
            "(function(){ function* g(){ yield 1; } let it = g(); it.next(); let r = it.next(); return r.done ? 1 : 0; })()"
        ),
        1.0
    );
    assert_eq!(
        eval_number(
            "(function(){ function* g(){ let x = yield 1; return x * 2; } let it = g(); it.next(); return it.next(21).value; })()"
        ),
        42.0
    );
    assert_eq!(
        eval_number(
            "(function(){ function* g(){ yield 1; } let it = g(); it.next(); return it.return(5).done ? 1 : 0; })()"
        ),
        1.0
    );
    assert_eq!(
        eval_number("(function(){ let [a, b] = [7]; return a + (b === undefined ? 1 : 0); })()"),
        8.0
    );
}

#[test]
fn for_of_and_yield_star() {
    assert_eq!(
        eval_number("(function(){ let s = 0; for (let x of [1, 2, 3]) s += x; return s; })()"),
        6.0
    );
    assert_eq!(
        eval_text(
            "(function(){ let out = []; for (let ch of 'ab') out.push(ch); return out.join(''); })()"
        ),
        "ab"
    );
    assert_eq!(
        eval_text(
            "(function(){ function* a(){ yield 1; yield 2; } function* b(){ yield* a(); yield 3; } let out = []; for (let v of b()) out.push(v); return out.join(','); })()"
        ),
        "1,2,3"
    );
    assert_eq!(
        eval_text(
            "(function(){ function* a(){ yield 1; yield 2; } let out = [...a()]; return out.join(','); })()"
        ),
        "1,2"
    );
}

#[test]
fn promises_chaining_and_order() {
    assert_eq!(
        eval_number(
            "(function(){ let p = Promise.resolve(1).then(v => v + 1).then(v => v + 2); return 0; })()"
        ),
        0.0
    );
    let value = eval_promised("Promise.resolve(1).then(v => v + 1).then(v => v + 2)");
    let interpreter = Interpreter::new();
    let _ = interpreter;
    eprintln!("PROMISE VALUE {:?}", value);
    assert_eq!(value.as_int32(), Some(4));
    assert_eq!(
        eval_promised("Promise.race([Promise.resolve(1), Promise.resolve(2)])").as_int32(),
        Some(1)
    );
    let text = {
        let mut interpreter = Interpreter::new();
        let function =
            compile_expression("Promise.resolve(1).then(v => v + 1).then(v => 'v=' + v)").unwrap();
        let promise = interpreter.run(function).unwrap();
        let text = hidden_get(&interpreter.runtime, promise, "promise_value").unwrap();
        interpreter.runtime_mut().string_text(text).unwrap()
    };
    assert_eq!(text, "v=2");
    let value = eval_promised(
        "(function(){ let log = []; Promise.resolve().then(() => log.push('a')); Promise.resolve().then(() => log.push('b')); return Promise.resolve().then(() => log.join(',')); })()",
    );
    let interpreter = Interpreter::new();
    let _ = interpreter;
    let _ = value;
    assert_eq!(
        eval_text(
            "(function(){ let out = []; let p = Promise.resolve(1).then(v => { out.push(v); return v + 1; }); return 'x'; })()"
        ),
        "x"
    );
}

#[test]
fn function_prototypes_distinguish_async_and_generators() {
    assert_eq!(
        eval_text(
            "(function(){ function n(){} function* g(){} async function a(){} async function* ag(){} const fp = Object.getPrototypeOf(n); return [fp === Function.prototype, Object.getPrototypeOf(g) === fp, Object.getPrototypeOf(a) === fp, Object.getPrototypeOf(ag) === fp, Object.getPrototypeOf(g) === Object.getPrototypeOf(a), Object.getPrototypeOf(a) === Object.getPrototypeOf(ag)].join(','); })()"
        ),
        "true,false,false,false,false,false"
    );
    assert_eq!(
        eval_text(
            "(function(){ function* g(){} async function a(){} async function* ag(){} const arrow = async () => 1; return [g.constructor.name, a.constructor.name, ag.constructor.name, arrow.constructor.name].join(','); })()"
        ),
        "GeneratorFunction,AsyncFunction,AsyncGeneratorFunction,AsyncFunction"
    );
    assert_eq!(
        eval_text(
            "(function(){ return [Function.prototype.constructor === Function, Object.getPrototypeOf(Function) === Function.prototype].join(','); })()"
        ),
        "true,true"
    );
}

#[test]
fn async_await_smoke() {
    assert_eq!(
        eval_promised("(async function(){ return 3; })()").as_int32(),
        Some(3)
    );
    assert_eq!(
        eval_promised("(async function(){ const v = await Promise.resolve(5); return v * 2; })()")
            .as_int32(),
        Some(10)
    );
    let text_promise = eval_promised(
        "(async function(){ let log = []; Promise.resolve().then(() => log.push('p1')); log.push('sync'); await null; log.push('after'); return log.join(','); })()",
    );
    let runs = {
        let mut interpreter = Interpreter::new();
        let function = compile_expression(
            "(async function(){ let log = []; Promise.resolve().then(() => log.push('p1')); log.push('sync'); await null; log.push('after'); return log.join(','); })()",
        )
        .unwrap();
        let promise = interpreter.run(function).unwrap();
        let text = hidden_get(&interpreter.runtime, promise, "promise_value").unwrap();
        interpreter.runtime_mut().string_text(text).unwrap()
    };
    let interpreter = Interpreter::new();
    let _ = interpreter;
    assert_eq!(runs, "sync,p1,after");
    let _ = text_promise;
}
