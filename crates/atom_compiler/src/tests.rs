use atom_bytecode::verify;

use crate::{compile_expression, compile_module, compile_script};

#[test]
fn compiles_script_with_function_and_loop() {
    let info = compile_script(
        "function sum(n) { let s = 0; for (let i = 1; i <= n; i++) s += i; return s; } sum(10);",
    )
    .expect("compila");
    assert_eq!(verify(&info), Ok(()));
    assert_eq!(info.functions.len(), 1);
    assert_eq!(info.functions[0].name, "sum");
    let text = info.disassemble();
    assert!(text.contains("function sum"));
    assert!(text.contains("DeclareLet"));
    assert!(text.contains("Le"));
}

#[test]
fn compiles_module_imports_and_exports() {
    let info =
        compile_module("import { x } from './m.js'; export const y = x + 1; export default y;")
            .expect("compila módulo");
    assert_eq!(verify(&info), Ok(()));
    assert!(info.is_module);
    let text = info.disassemble();
    assert!(text.contains("ImportModule"));
    assert!(text.contains("ExportStar") || text.contains("DefineProp"));
}

#[test]
fn compiles_classes_async_and_generators() {
    let source = r#"
        class A { constructor(x) { this.x = x; } getX() { return this.x; } }
        class B extends A { constructor(x) { super(x); this.y = 2; } }
        async function f(x) { return await x; }
        function* g() { yield 1; yield* [2, 3]; }
        let tpl = `a${1 + 1}b`;
        let {a, ...rest} = {a: 1, b: 2};
        let [p, q] = [1, 2];
        try { throw new Error("x"); } catch (e) { } finally { }
    "#;
    let info = compile_script(source).expect("compila");
    assert_eq!(verify(&info), Ok(()));
    let text = info.disassemble();
    assert!(text.contains("async"));
    assert!(text.contains("generator"));
    assert!(text.contains("SuperCall"));
    assert!(text.contains("Yield"));
    assert!(text.contains("ObjectRest"));
}

#[test]
fn compiles_expressions() {
    let info = compile_expression("a?.b?.(1) ?? 2").expect("compila");
    assert_eq!(verify(&info), Ok(()));
    let text = info.disassemble();
    assert!(text.contains("JumpIfNullish"));
    let info = compile_expression("x = 1; x -= 2; x++").expect_err("sequência não é expressão");
    assert!(info.to_string().contains("expressão"));

    let info = compile_expression("({m() { return 1; }, get v() { return 2; }})").expect("compila");
    assert_eq!(verify(&info), Ok(()));
    let text = info.disassemble();
    assert!(text.contains("DefineGetter"));
    assert!(text.contains("SetHome"));
}

#[test]
fn compiles_bigint_and_rejects_unsupported_syntax() {
    let info = compile_script("const x = 1n;").expect("bigint suportado");
    assert_eq!(verify(&info), Ok(()));
    assert!(info.disassemble().contains("1n"));
    let error = compile_script("yield 1;").expect_err("yield fora de gerador");
    assert!(error.to_string().contains("yield"));
}
