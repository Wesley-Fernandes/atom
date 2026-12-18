//! Testes da FE-04: erros de parse, early errors e diagnósticos do transformer.

use std::path::Path;

use super::*;

fn transpile_ok(source: &str, kind: SourceKind, language: Language, path: &str) -> Transpiled {
    match transpile(source, kind, language, Path::new(path)) {
        Ok(transpiled) => transpiled,
        Err(error) => panic!("esperava transpilação válida para {source:?}: {error}"),
    }
}

fn transpile_error(source: &str, kind: SourceKind, language: Language, path: &str) -> SyntaxError {
    match transpile(source, kind, language, Path::new(path)) {
        Ok(transpiled) => panic!(
            "esperava erro de transpilação para {source:?}: {}",
            transpiled.code
        ),
        Err(error) => error,
    }
}

#[test]
fn tsx_generic_arrow_requires_trailing_comma() {
    let error = transpile_error(
        "const id = <T>(x: T): T => x;\nid(1);\n",
        SourceKind::Module,
        Language::Tsx,
        "arrow.tsx",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 26, 25));
    assert!(error.message.contains("Unexpected token"));

    let output = transpile_ok(
        "const id = <T,>(x: T): T => x;\nid(1);\n",
        SourceKind::Module,
        Language::Tsx,
        "arrow.tsx",
    );
    assert_eq!(output.code, "const id = (x) => x;\nid(1);\n");
}

#[test]
fn jsx_in_plain_typescript_is_rejected() {
    let error = transpile_error(
        "const el = <div/>;",
        SourceKind::Module,
        Language::TypeScript,
        "view.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 16, 15));
    assert!(error.message.contains("Expected `>`"));
}

#[test]
fn typescript_parse_error_positions_use_utf16_and_utf8() {
    let error = transpile_error(
        "const s = \"😀\";\nconst n: number = ;\n",
        SourceKind::Script,
        Language::TypeScript,
        "error.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (2, 19, 36));
    assert!(error.message.contains("Unexpected token"));
}

#[test]
fn semantic_early_errors_are_rejected() {
    let cases = [
        (
            "let x = 1; let x = 2;",
            SourceKind::Script,
            Language::TypeScript,
            "already been declared",
        ),
        (
            "import x from \"y\"; let x = 1; x;",
            SourceKind::Module,
            Language::TypeScript,
            "already been declared",
        ),
        (
            "with (obj) { x; }",
            SourceKind::Script,
            Language::TypeScript,
            "'with' statements are not allowed",
        ),
        (
            "function f(a?: number, b: number) {}",
            SourceKind::Script,
            Language::TypeScript,
            "A required parameter cannot follow an optional parameter.",
        ),
        (
            "abstract class A { abstract f(): void {} }",
            SourceKind::Script,
            Language::TypeScript,
            "Method 'f' cannot have an implementation because it is marked abstract.",
        ),
    ];
    for (source, kind, language, expected) in cases {
        let error = transpile_error(source, kind, language, "semantic.ts");
        assert!(
            error.message.contains(expected),
            "{source:?}: {}",
            error.message
        );
        assert!(
            error.line >= 1 && error.column >= 1,
            "{source:?}: {error:?}"
        );
    }

    let error = transpile_error(
        "import x from \"y\"; let x = 1; x;",
        SourceKind::Module,
        Language::TypeScript,
        "semantic.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 24, 23));

    let error = transpile_error(
        "function f(a?: number, b: number) {}",
        SourceKind::Script,
        Language::TypeScript,
        "semantic.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 24, 23));
}

#[test]
fn transformer_diagnostics_are_returned_as_syntax_errors() {
    let cases = [
        (
            "namespace N { export let x = 1; }\nN.x;\n",
            SourceKind::Script,
            Language::TypeScript,
            "Namespaces exporting non-const",
        ),
        (
            "const el = <svg:path />;",
            SourceKind::Module,
            Language::Tsx,
            "Namespace tags are not supported by default",
        ),
        (
            "const el = <div key />;",
            SourceKind::Module,
            Language::Tsx,
            "Please provide an explicit key value",
        ),
        (
            "const x = 1; export = x;",
            SourceKind::Module,
            Language::TypeScript,
            "Export assignment cannot be used when targeting ECMAScript modules.",
        ),
        (
            "import fs = require(\"fs\");\nfs;\n",
            SourceKind::Module,
            Language::TypeScript,
            "Import assignment cannot be used when targeting ECMAScript modules.",
        ),
    ];
    for (source, kind, language, expected) in cases {
        let error = transpile_error(source, kind, language, "diagnostic.ts");
        assert!(
            error.message.contains(expected),
            "{source:?}: {}",
            error.message
        );
        assert!(
            error.line >= 1 && error.column >= 1,
            "{source:?}: {error:?}"
        );
    }

    let error = transpile_error(
        "namespace N { export let x = 1; }\nN.x;\n",
        SourceKind::Script,
        Language::TypeScript,
        "diagnostic.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 26, 25));

    let error = transpile_error(
        "const el = <svg:path />;",
        SourceKind::Module,
        Language::Tsx,
        "diagnostic.tsx",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 13, 12));

    let error = transpile_error(
        "const el = <div key />;",
        SourceKind::Module,
        Language::Tsx,
        "diagnostic.tsx",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 17, 16));

    let error = transpile_error(
        "const x = 1; export = x;",
        SourceKind::Module,
        Language::TypeScript,
        "diagnostic.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 14, 13));

    let error = transpile_error(
        "import fs = require(\"fs\");\nfs;\n",
        SourceKind::Module,
        Language::TypeScript,
        "diagnostic.ts",
    );
    assert_eq!((error.line, error.column, error.offset), (1, 1, 0));
}

#[test]
fn script_mode_allows_classic_cjs_syntax() {
    let output = transpile_ok(
        "const x = 1;\nexport = x;\n",
        SourceKind::Script,
        Language::TypeScript,
        "cjs.ts",
    );
    assert_eq!(output.code, "const x = 1;\nmodule.exports = x;\n");

    let output = transpile_ok(
        "import fs = require(\"fs\");\nfs;\n",
        SourceKind::Script,
        Language::TypeScript,
        "cjs.ts",
    );
    assert_eq!(output.code, "const fs = require(\"fs\");\nfs;\n");

    for kind in [SourceKind::Script, SourceKind::Module] {
        let output = transpile_ok(
            "const x: number = 1;\n",
            kind,
            Language::TypeScript,
            "types.ts",
        );
        assert_eq!(output.code, "const x = 1;\n");
    }
}

#[test]
fn transpile_does_not_type_check() {
    let output = transpile_ok(
        "const x: number = \"text\";\n",
        SourceKind::Script,
        Language::TypeScript,
        "no-typecheck.ts",
    );
    assert_eq!(output.code, "const x = \"text\";\n");
}

#[test]
fn malformed_inputs_return_syntax_errors_with_valid_positions() {
    let sources = [
        "const = ;",
        "if (",
        "let x = 1; let x = 2;",
        "enum E {",
        "namespace {",
        "const x: = 1;",
        "const el = <div>;",
        "const r = /[/;",
    ];
    for source in sources {
        for kind in [SourceKind::Script, SourceKind::Module] {
            for language in [Language::TypeScript, Language::Tsx] {
                let error = transpile_error(source, kind, language, "malformed.ts");
                assert!(
                    error.line >= 1 && error.column >= 1,
                    "{source:?} ({kind:?}, {language:?}): {error:?}"
                );
                assert!(
                    error.offset as usize <= source.len(),
                    "{source:?} ({kind:?}, {language:?}): {error:?}"
                );
                assert!(
                    !error.message.is_empty(),
                    "{source:?} ({kind:?}, {language:?})"
                );
            }
        }
    }
}
