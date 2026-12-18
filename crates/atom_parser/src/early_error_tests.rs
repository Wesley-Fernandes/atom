//! Testes da FE-03: early errors semânticos rejeitados por `parse`.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;

fn parse_error(source: &str, kind: SourceKind) -> SyntaxError {
    let allocator = Allocator::default();
    match parse(&allocator, source, kind) {
        Ok(_) => panic!("esperava early error para {source:?} ({kind:?})"),
        Err(error) => error,
    }
}

fn assert_parses(source: &str, kind: SourceKind) {
    let allocator = Allocator::default();
    if let Err(error) = parse(&allocator, source, kind) {
        panic!("esperava parse válido para {source:?} ({kind:?}): {error}");
    }
}

fn assert_rejected_cases(cases: &[(&str, SourceKind)]) {
    for (source, kind) in cases {
        let error = parse_error(source, *kind);
        assert!(
            error.line >= 1 && error.column >= 1 && !error.message.is_empty(),
            "{source:?}: {error:?}"
        );
        let offset = error.offset as usize;
        assert!(offset <= source.len(), "{source:?}: {error:?}");
    }
}

#[test]
fn module_declarations_outside_module_are_rejected() {
    for source in [
        "import x from \"y\";",
        "export const x = 1;",
        "export default 1;",
        "export * from \"mod\";",
        "export { x } from \"mod\";",
    ] {
        let error = parse_error(source, SourceKind::Script);
        assert!(
            error.message.contains("outside a module"),
            "{source:?}: {}",
            error.message
        );
    }
}

#[test]
fn module_declarations_must_be_top_level_in_module() {
    assert_rejected_cases(&[
        ("{ import x from \"y\"; }", SourceKind::Module),
        ("{ export const x = 1; }", SourceKind::Module),
        ("if (true) import x from \"y\";", SourceKind::Module),
        ("function f() { export const x = 1; }", SourceKind::Module),
    ]);
}

#[test]
fn unresolved_exports_are_rejected() {
    let error = parse_error("export { nada };", SourceKind::Module);
    assert!(
        error.message.contains("Export 'nada' is not defined"),
        "mensagem: {}",
        error.message
    );
    assert_eq!(error.line, 1);
    assert_eq!(error.column, 10);
    assert_eq!(error.offset, 9);

    // Export de binding local e reexport de outro módulo são válidos.
    assert_parses("const x = 1;\nexport { x };\n", SourceKind::Module);
    assert_parses(
        "export { x as y } from \"mod\";\nexport * from \"outro\";\n",
        SourceKind::Module,
    );
}

#[test]
fn lexical_and_var_redeclarations_are_rejected() {
    assert_rejected_cases(&[
        ("let a; let a;", SourceKind::Script),
        ("let a; var a;", SourceKind::Script),
        ("const a = 1; var a = 2;", SourceKind::Module),
        ("const a = 1; var a = 2;", SourceKind::Script),
        ("{ let x; let x; }", SourceKind::Script),
        (
            "switch (x) { default: break; default: break; }",
            SourceKind::Script,
        ),
        ("try {} catch (e) { let e; }", SourceKind::Script),
        ("class C {} class C {}", SourceKind::Script),
        ("function f() {} let f;", SourceKind::Script),
        ("import x from \"y\"; let x;", SourceKind::Module),
        ("let x; import x from \"y\";", SourceKind::Module),
        ("import x from \"y\"; var x;", SourceKind::Module),
        ("var x; import x from \"y\";", SourceKind::Module),
        ("import x from \"y\"; function x() {}", SourceKind::Module),
        ("import x from \"y\"; class x {}", SourceKind::Module),
        (
            "import x from \"y\"; import x from \"z\";",
            SourceKind::Module,
        ),
        ("import x from \"y\"; { var x; }", SourceKind::Module),
        ("import { a as x } from \"y\"; let x;", SourceKind::Module),
        ("import * as x from \"y\"; const x = 1;", SourceKind::Module),
        ("function f() {} function f() {}", SourceKind::Module),
    ]);

    assert_parses("let a; { let a; }", SourceKind::Script);
    assert_parses("if (true) { let x; } { let x; }", SourceKind::Script);
    assert_parses("try {} catch (e) { var e; }", SourceKind::Script);
    assert_parses("function f() {} function f() {}", SourceKind::Script);
    assert_parses("for (let x of []); let x;", SourceKind::Script);
    assert_parses("import x from \"y\"; { let x; }", SourceKind::Module);
    assert_parses("export { x }; import x from \"y\";", SourceKind::Module);
}

#[test]
fn strict_mode_directive_conflicts_with_non_simple_parameters() {
    let error = parse_error("function f(a = 1) { \"use strict\"; }", SourceKind::Script);
    assert!(
        error.message.contains("use strict"),
        "mensagem: {}",
        error.message
    );
    assert_rejected_cases(&[
        ("function f({ a }) { \"use strict\"; }", SourceKind::Script),
        (
            "function f(...rest) { \"use strict\"; }",
            SourceKind::Script,
        ),
        (
            "const f = (a = 1) => { \"use strict\"; };",
            SourceKind::Script,
        ),
    ]);
    assert_parses("function f(a = 1) { return a; }", SourceKind::Script);
    assert_parses(
        "function f(a) { \"use strict\"; return a; }",
        SourceKind::Script,
    );
}

#[test]
fn duplicate_parameters_depend_on_strict_mode() {
    assert_parses("function f(a, a) { return a; }", SourceKind::Script);
    assert_rejected_cases(&[
        (
            "function f(a, a) { \"use strict\"; return a; }",
            SourceKind::Script,
        ),
        ("function f(a, a) { return a; }", SourceKind::Module),
        ("(function (a, a) { return a; });", SourceKind::Module),
    ]);
}

#[test]
fn strict_mode_early_errors_cover_with_delete_and_octals() {
    assert_parses("with ({}) {}", SourceKind::Script);
    assert_parses("delete x;", SourceKind::Script);
    assert_parses("010;", SourceKind::Script);
    assert_parses("\"use strict\"; delete x.y;", SourceKind::Script);

    assert_rejected_cases(&[
        ("\"use strict\"; with ({}) {}", SourceKind::Script),
        ("with ({}) {}", SourceKind::Module),
        ("\"use strict\"; delete x;", SourceKind::Script),
        ("delete x;", SourceKind::Module),
        ("\"use strict\"; 010;", SourceKind::Script),
        ("010;", SourceKind::Module),
        ("\"use strict\"; \"\\01\";", SourceKind::Script),
        ("\"use strict\"; var eval = 1;", SourceKind::Script),
        ("\"use strict\"; arguments = 1;", SourceKind::Script),
        ("\"use strict\"; var yield = 1;", SourceKind::Script),
        ("var public = 1;", SourceKind::Module),
        ("label: function f() {}", SourceKind::Module),
        ("\"use strict\"; label: function f() {}", SourceKind::Script),
        (
            "\"use strict\"; if (true) function f() {}",
            SourceKind::Script,
        ),
        (
            "\"use strict\"; for (;;) function f() {}",
            SourceKind::Script,
        ),
        ("for (;;) function f() {}", SourceKind::Script),
    ]);
    assert_parses("if (true) function f() {}", SourceKind::Script);
    assert_parses(
        "\"use strict\"; for (;;) { function f() {} }",
        SourceKind::Script,
    );
}

#[test]
fn break_and_continue_validate_targets_and_labels() {
    assert_rejected_cases(&[
        ("break;", SourceKind::Script),
        ("continue;", SourceKind::Script),
        ("function f() { break; }", SourceKind::Script),
        ("a: a: while (true) {}", SourceKind::Script),
        ("escape: { continue escape; }", SourceKind::Script),
        (
            "outer: while (true) { function f() { break outer; } }",
            SourceKind::Script,
        ),
    ]);

    assert_parses("a: { break a; }", SourceKind::Script);
    assert_parses("a: while (true) { b: { break a; } }", SourceKind::Script);
    assert_parses(
        "escape: while (true) { continue escape; }",
        SourceKind::Script,
    );
}

#[test]
fn class_early_errors_cover_constructor_super_arguments_and_private_names() {
    assert_parses(
        "class C extends B { constructor() { super(); } }",
        SourceKind::Script,
    );
    assert_parses(
        "class C extends B { static { this; } m() { return super.x; } }",
        SourceKind::Script,
    );

    assert_rejected_cases(&[
        (
            "class C { constructor() {} constructor() {} }",
            SourceKind::Script,
        ),
        ("super.x;", SourceKind::Script),
        ("function f() { super.x; }", SourceKind::Script),
        ("class C { static { await x; } }", SourceKind::Module),
        ("class C { x = arguments; }", SourceKind::Script),
        ("class C { static { arguments; } }", SourceKind::Script),
        ("#x in obj;", SourceKind::Script),
        (
            "class C { #x; m() { return #y in this; } }",
            SourceKind::Script,
        ),
    ]);
}

#[test]
fn for_in_and_for_of_reject_initializers_and_multiple_declarators() {
    assert_rejected_cases(&[
        ("for (let x = 1 of []) {}", SourceKind::Script),
        ("for (var x = 1 of []) {}", SourceKind::Script),
        ("for (let x, y of []) {}", SourceKind::Script),
        ("for (const x = 1 in {}) {}", SourceKind::Script),
        ("for (let x, y in {}) {}", SourceKind::Script),
    ]);

    assert_parses("for (let x of []) {}", SourceKind::Script);
    assert_parses("for (const x in {}) {}", SourceKind::Script);
    assert_parses("for (var x = 1 in {}) {}", SourceKind::Script);
}

#[test]
fn context_specific_expressions_outside_allowed_contexts_are_rejected() {
    assert_rejected_cases(&[
        ("new.target;", SourceKind::Script),
        ("new.target;", SourceKind::Module),
        ("import.meta;", SourceKind::Script),
    ]);

    assert_parses("function f() { new.target; }", SourceKind::Script);
    assert_parses("import.meta;", SourceKind::Module);
    assert_parses("async function f() { await 1; }", SourceKind::Script);
    assert_parses("function* g() { yield; }", SourceKind::Script);
}

#[test]
fn early_errors_report_line_column_and_utf16_offset() {
    let source = "\"use strict\";\n  const s = '😀'; with ({}) {}\n";
    let error = parse_error(source, SourceKind::Script);
    let with_offset = source.find("with").expect("with na fonte");
    assert_eq!(error.offset as usize, with_offset);
    assert_eq!(error.line, 2);
    let prefix = &source[source.find('\n').unwrap() + 1..with_offset];
    let expected_column = 1 + prefix.encode_utf16().count();
    assert_eq!(error.column as usize, expected_column);
    assert!(
        error.message.contains("with"),
        "mensagem: {}",
        error.message
    );

    let duplicate = parse_error("let valor = 1;\nlet valor = 2;\n", SourceKind::Script);
    assert!(duplicate.line >= 1 && duplicate.column >= 1);
    assert!(duplicate.message.contains("already been declared"));

    let module_source = "let nome = '😀';\nlet valor = 1;\nexport { nada };\n";
    let module_error = parse_error(module_source, SourceKind::Module);
    let nada = module_source.find("nada").expect("export nada");
    assert_eq!(module_error.offset as usize, nada);
    assert_eq!(module_error.line, 3);
    let line_start = module_source[..nada].rfind('\n').map_or(0, |i| i + 1);
    let expected_column = 1 + module_source[line_start..nada].encode_utf16().count();
    assert_eq!(module_error.column as usize, expected_column);
    assert!(
        module_error
            .message
            .contains("Export 'nada' is not defined"),
        "mensagem: {}",
        module_error.message
    );
}

fn test262_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/test262/test")
}

fn read_test262(relative: &str) -> (String, SourceKind, Option<String>) {
    let path = test262_root().join(relative);
    let source = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("fixture do test262 {}: {error}", path.display()));
    let header_end = source
        .find("---*/")
        .unwrap_or_else(|| panic!("metadados ausentes em {relative}"));
    let header_start = source[..header_end]
        .find("/*---")
        .unwrap_or_else(|| panic!("frontmatter ausente em {relative}"));
    let metadata = &source[header_start..header_end];
    assert!(metadata.contains("negative:"), "{relative} sem negative");
    assert!(
        metadata.contains("phase: parse"),
        "{relative} nao e phase: parse"
    );
    assert!(
        metadata.contains("type: SyntaxError"),
        "{relative} nao espera SyntaxError"
    );
    let flags = metadata
        .find("flags:")
        .map(|start| {
            let rest = &metadata[start + "flags:".len()..];
            let open = rest.find('[').unwrap_or(0);
            let close = rest[open..].find(']').unwrap_or(0);
            &rest[open..=open + close]
        })
        .unwrap_or("");
    let kind = if flags.contains("module") {
        SourceKind::Module
    } else {
        SourceKind::Script
    };
    let strict_wrap = flags.contains("onlyStrict");
    (
        source,
        kind,
        strict_wrap.then(|| "\"use strict\";\n".to_string()),
    )
}

#[test]
fn test262_negative_parse_cases_fail() {
    let cases = [
        "language/module-code/early-dup-lex.js",
        "language/module-code/early-export-unresolvable.js",
        "language/module-code/early-import-arguments.js",
        "language/module-code/early-new-target.js",
        "language/module-code/early-strict-mode.js",
        "language/module-code/early-super.js",
        "language/module-code/early-undef-break.js",
        "language/expressions/delete/identifier-strict.js",
        "language/statements/with/strict-script.js",
        "language/statements/labeled/decl-fun-strict.js",
        "language/statements/break/static-init-without-label.js",
        "language/statements/continue/static-init-with-label.js",
    ];
    for relative in cases {
        let (source, kind, prefix) = read_test262(relative);
        let allocator = Allocator::default();
        let text = format!("{}{source}", prefix.unwrap_or_default());
        let error = match parse(&allocator, &text, kind) {
            Ok(_) => panic!("test262 {relative} deveria falhar no parse"),
            Err(error) => error,
        };
        assert!(
            error.line >= 1 && error.column >= 1 && !error.message.is_empty(),
            "{relative}: {error:?}"
        );
        assert!(error.offset as usize <= text.len(), "{relative}: {error:?}");
    }
}
