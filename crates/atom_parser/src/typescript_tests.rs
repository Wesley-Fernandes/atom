//! Testes da FE-04: transpilação TypeScript/TSX com source map.

use std::path::Path;

use super::*;

fn transpile_ok(source: &str, kind: SourceKind, language: Language, path: &str) -> Transpiled {
    match transpile(source, kind, language, Path::new(path)) {
        Ok(transpiled) => transpiled,
        Err(error) => panic!("esperava transpilação válida para {source:?}: {error}"),
    }
}

#[test]
fn fixture_typescript_transpiles_with_source_map() {
    let source = include_str!("../../../tests/fixtures/parser/typescript.ts");
    let output = transpile_ok(
        source,
        SourceKind::Module,
        Language::TypeScript,
        "typescript.ts",
    );
    assert_eq!(
        output.code,
        include_str!("../../../tests/fixtures/parser/typescript.js")
    );
    assert_eq!(
        output.source_map,
        include_str!("../../../tests/fixtures/parser/typescript.js.map")
    );
    assert!(output.source_map.contains("\"version\":3"));
    assert!(
        output
            .source_map
            .contains("\"sources\":[\"typescript.ts\"]")
    );
    assert!(output.source_map.contains("\"sourcesContent\""));
    assert!(output.source_map.contains("\"mappings\":\""));
    assert!(!output.code.contains("interface"));
    assert!(!output.code.contains("namespace"));
    assert!(!output.code.contains(": number"));
}

#[test]
fn fixture_tsx_transpiles_with_source_map() {
    let source = include_str!("../../../tests/fixtures/parser/tsx.tsx");
    let output = transpile_ok(source, SourceKind::Module, Language::Tsx, "tsx.tsx");
    assert_eq!(
        output.code,
        include_str!("../../../tests/fixtures/parser/tsx.js")
    );
    assert_eq!(
        output.source_map,
        include_str!("../../../tests/fixtures/parser/tsx.js.map")
    );
    assert!(output.source_map.contains("\"sources\":[\"tsx.tsx\"]"));
    assert!(output.source_map.contains("\"sourcesContent\""));
    assert!(output.code.contains("React.createElement"));
    assert!(output.code.contains("React.Fragment"));
    assert!(!output.code.contains("import"));
    assert!(!output.code.contains("interface"));
    assert!(!output.code.contains("Props"));
}

#[test]
fn source_map_records_path_original_content_and_mappings() {
    let output = transpile_ok(
        "const x: number = 1;\n",
        SourceKind::Module,
        Language::TypeScript,
        "src/input.ts",
    );
    assert_eq!(output.code, "const x = 1;\n");
    assert!(output.source_map.starts_with("{\"version\":3,"));
    assert!(output.source_map.contains("\"sources\":[\"src/input.ts\"]"));
    assert!(
        output
            .source_map
            .contains("\"sourcesContent\":[\"const x: number = 1;\\n\"]")
    );
    assert!(output.source_map.contains("\"names\":[\"x: number\"]"));
    assert!(output.source_map.contains("\"mappings\":\"AAAA"));
}

#[test]
fn empty_source_transpiles_with_empty_map() {
    let output = transpile_ok("", SourceKind::Script, Language::TypeScript, "empty.ts");
    assert_eq!(output.code, "");
    assert!(output.source_map.contains("\"sources\":[\"empty.ts\"]"));
    assert!(output.source_map.contains("\"sourcesContent\":[\"\"]"));
    assert!(output.source_map.contains("\"mappings\":\"\""));
}

#[test]
fn types_and_type_only_imports_are_erased() {
    let output = transpile_ok(
        "import type { User } from \"./user\";\n\
         export interface Point { x: number; }\n\
         export type ID = string | number;\n\
         export const id: ID = \"a\";\n",
        SourceKind::Module,
        Language::TypeScript,
        "types.ts",
    );
    assert_eq!(output.code, "export const id = \"a\";\n");

    let output = transpile_ok(
        "export type { User } from \"./user\";\n",
        SourceKind::Module,
        Language::TypeScript,
        "types.ts",
    );
    assert_eq!(output.code, "export {};\n");
}

#[test]
fn typescript_as_satisfies_and_generic_arrow_are_erased() {
    let output = transpile_ok(
        "const value = (1 as number) satisfies number;\n",
        SourceKind::Module,
        Language::TypeScript,
        "syntax.ts",
    );
    assert_eq!(output.code, "const value = 1;\n");

    let output = transpile_ok(
        "const id = <T>(x: T): T => x;\nid(1);\n",
        SourceKind::Module,
        Language::TypeScript,
        "arrow.ts",
    );
    assert_eq!(output.code, "const id = (x) => x;\nid(1);\n");
}

#[test]
fn typescript_enums_become_iife_with_reverse_mappings() {
    let output = transpile_ok(
        "enum Direction { Up, Down = 4, Left = \"left\" }\n\
         const d: Direction = Direction.Up;\n",
        SourceKind::Module,
        Language::TypeScript,
        "enum.ts",
    );
    assert_eq!(
        output.code,
        "var Direction = /* @__PURE__ */ function(Direction) {\n\
         \tDirection[Direction[\"Up\"] = 0] = \"Up\";\n\
         \tDirection[Direction[\"Down\"] = 4] = \"Down\";\n\
         \tDirection[\"Left\"] = \"left\";\n\
         \treturn Direction;\n\
         }(Direction || {});\n\
         const d = Direction.Up;\n"
    );
    assert!(
        output
            .code
            .contains("Direction[Direction[\"Up\"] = 0] = \"Up\";")
    );
    assert!(output.code.contains("Direction[\"Left\"] = \"left\";"));
    assert!(!output.code.contains("Direction[\"Left\"] = \"Left\""));
}

#[test]
fn const_enums_are_transformed() {
    let output = transpile_ok(
        "const enum Flags { None = 0, Read = 1 }\n\
         const f: Flags = Flags.Read;\n",
        SourceKind::Module,
        Language::TypeScript,
        "enum.ts",
    );
    assert_eq!(
        output.code,
        "var Flags = /* @__PURE__ */ function(Flags) {\n\
         \tFlags[Flags[\"None\"] = 0] = \"None\";\n\
         \tFlags[Flags[\"Read\"] = 1] = \"Read\";\n\
         \treturn Flags;\n\
         }(Flags || {});\n\
         const f = Flags.Read;\n"
    );
}

#[test]
fn typescript_namespaces_become_nested_iifes() {
    let output = transpile_ok(
        "namespace A.B { export const value: number = 1; }\nA.B.value;\n",
        SourceKind::Module,
        Language::TypeScript,
        "ns.ts",
    );
    assert_eq!(
        output.code,
        "let A;\n\
         (function(_A) {\n\
         \tlet B;\n\
         \t(function(_B) {\n\
         \t\tconst value = _B.value = 1;\n\
         \t})(B || (B = _A.B || (_A.B = {})));\n\
         })(A || (A = {}));\n\
         A.B.value;\n"
    );

    let output = transpile_ok(
        "export namespace N { export const x = 1; }\n",
        SourceKind::Module,
        Language::TypeScript,
        "ns.ts",
    );
    assert!(output.code.starts_with("export let N;\n"));
    assert!(output.code.contains("(function(_N) {"));
    assert!(output.code.contains("const x = _N.x = 1;"));
}

#[test]
fn declarations_and_abstract_members_are_erased() {
    let output = transpile_ok(
        "declare namespace N { const x: number; }\n\
         declare function f(x: number): string;\n\
         export const n = 1;\n",
        SourceKind::Module,
        Language::TypeScript,
        "decl.ts",
    );
    assert_eq!(output.code, "export const n = 1;\n");

    let output = transpile_ok(
        "abstract class Base { abstract run(): void; }\n\
         class Impl extends Base { run(): void {} }\n",
        SourceKind::Module,
        Language::TypeScript,
        "class.ts",
    );
    assert_eq!(
        output.code,
        "class Base {}\nclass Impl extends Base {\n\trun() {}\n}\n"
    );
}

#[test]
fn tsx_uses_classic_react_runtime_without_injected_imports() {
    let output = transpile_ok(
        "const el = <div title=\"hi\">Hello, {name}!</div>;\n",
        SourceKind::Module,
        Language::Tsx,
        "view.tsx",
    );
    assert_eq!(
        output.code,
        "const el = /* @__PURE__ */ React.createElement(\"div\", { title: \"hi\" }, \"Hello, \", name, \"!\");\n"
    );

    let output = transpile_ok(
        "const items = [1, 2];\n\
         const list = <>{items.map((n) => <span key={n}>{n}</span>)}</>;\n",
        SourceKind::Module,
        Language::Tsx,
        "list.tsx",
    );
    assert_eq!(
        output.code,
        "const items = [1, 2];\n\
         const list = /* @__PURE__ */ React.createElement(React.Fragment, null, items.map((n) => /* @__PURE__ */ React.createElement(\"span\", { key: n }, n)));\n"
    );
    assert!(!output.code.contains("import"));
    assert!(output.code.contains("React.Fragment"));
}

#[test]
fn tsx_works_in_script_mode() {
    let output = transpile_ok(
        "const el = <br />;\n",
        SourceKind::Script,
        Language::Tsx,
        "script.tsx",
    );
    assert_eq!(
        output.code,
        "const el = /* @__PURE__ */ React.createElement(\"br\", null);\n"
    );
    assert!(output.source_map.contains("\"sources\":[\"script.tsx\"]"));
}
