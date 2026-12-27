//! Testes unitários do xtask: resumo/falhas de comandos, parsing de
//! `Cargo.toml`/`tests/map.toml`, git status e seleção de `--changed`.

use crate::process;
use crate::workspace::{
    self, TestMap, Workspace, parse_cargo_toml, parse_git_status, parse_test_map, plan_changed,
};

const MAP: &str = r#"
# mapa de teste
[modules.atom_parser]
crate = "atom_parser"
test262 = [
  "language/literals/boolean",
  "language/white-space",
]
fixtures = ["tests/fixtures/parser"]

[modules.atom_node]
crate = "atom_node"
test262 = ["language/module-code/parse-err"]
fixtures = ["tests/fixtures/node"]
"#;

fn sample_map() -> TestMap {
    parse_test_map(MAP)
}

fn sample_workspace() -> Workspace {
    workspace::workspace_from(&[
        ("atom_value", &[]),
        ("atom_gc", &["atom_value"]),
        ("atom_objects", &["atom_value", "atom_gc"]),
        ("atom_bytecode", &["atom_value"]),
        ("atom_parser", &[]),
        ("atom_compiler", &["atom_parser", "atom_bytecode"]),
        (
            "atom_interp",
            &["atom_value", "atom_gc", "atom_objects", "atom_bytecode"],
        ),
        ("atom_builtins", &["atom_value", "atom_gc", "atom_objects"]),
        (
            "atom_jit",
            &["atom_value", "atom_gc", "atom_objects", "atom_bytecode"],
        ),
        (
            "atom_vm",
            &[
                "atom_value",
                "atom_gc",
                "atom_objects",
                "atom_bytecode",
                "atom_interp",
                "atom_builtins",
                "atom_jit",
            ],
        ),
        ("atom_runtime", &["atom_vm"]),
        ("atom_node", &["atom_vm", "atom_runtime", "atom_objects"]),
        ("atom_napi", &["atom_vm"]),
        ("atom_cli", &["atom_node", "atom_runtime", "atom_vm"]),
        ("xtask", &[]),
    ])
}

fn changed(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| (*p).to_string()).collect()
}

#[test]
fn parse_test_summary_sums_multiple_binaries() {
    let output = "running 2 tests\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n\nrunning 3 tests\ntest result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out\n";
    let summary = process::parse_test_summary(output).expect("resumo");
    assert_eq!(summary.passed, 4);
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.ignored, 1);
    assert_eq!(summary.binaries, 2);
    assert!(process::parse_test_summary("sem testes aqui").is_none());
}

#[test]
fn extract_failures_test_blocks() {
    let output = "\
running 2 tests
test a ... ok
test b ... FAILED

failures:

---- b stdout ----
thread 'b' panicked at src/lib.rs:10:5:
boom

---- c stdout ----
assertion failed

failures:
    b
    c

test result: FAILED. 1 passed; 2 failed; 0 ignored
";
    let blocks = process::extract_failures(output);
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].starts_with("---- b stdout ----"));
    assert!(blocks[0].contains("boom"));
    assert!(blocks[1].contains("assertion failed"));
}

#[test]
fn extract_failures_compiler_errors() {
    let output = "\
error[E0425]: cannot find value `x` in this scope
 --> src/main.rs:3:5
  |
3 |     x
  |     ^ not found in this scope

warning: unused variable: `y`
 --> src/main.rs:4:9

error: could not compile `demo` (bin \"demo\") due to 1 previous error
";
    let blocks = process::extract_failures(output);
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].contains("E0425"));
    assert!(blocks[1].contains("could not compile"));
    assert!(!blocks[0].contains("warning:"));
}

#[test]
fn parse_cargo_toml_extracts_deps() {
    let text = r#"
[package]
name = "demo"
version = "0.1.0"

[dependencies]
atom_value = { path = "../atom_value" }
atom_gc = { path = "../atom_gc" }

[dev-dependencies]
atom_parser = { path = "../atom_parser" }

[dependencies.serde]
version = "1"
"#;
    let (name, deps) = parse_cargo_toml(text);
    assert_eq!(name.as_deref(), Some("demo"));
    assert_eq!(deps, vec!["atom_value", "atom_gc", "atom_parser", "serde"]);
}

#[test]
fn parse_test_map_reads_multiline_arrays() {
    let map = sample_map();
    assert_eq!(map.modules.len(), 2);
    let parser = map
        .modules
        .iter()
        .find(|m| m.name == "atom_parser")
        .expect("módulo atom_parser");
    assert_eq!(parser.crate_name, "atom_parser");
    assert_eq!(
        parser.test262,
        vec![
            "language/literals/boolean".to_string(),
            "language/white-space".to_string()
        ]
    );
    assert_eq!(parser.fixtures, vec!["tests/fixtures/parser".to_string()]);
    assert_eq!(
        map.all_test262_folders(),
        vec![
            "language/literals/boolean".to_string(),
            "language/module-code/parse-err".to_string(),
            "language/white-space".to_string()
        ]
    );
}

#[test]
fn parse_git_status_handles_renames_and_quotes() {
    let status = concat!(
        " M crates/atom_gc/src/lib.rs\n",
        "?? tests/fixtures/parser/a.js\n",
        "R  old/path.js -> crates/atom_node/src/new.rs\n",
        "\"?? tests/with space.js\"\n",
    );
    let files = parse_git_status(status);
    assert_eq!(
        files,
        vec![
            "crates/atom_gc/src/lib.rs",
            "tests/fixtures/parser/a.js",
            "crates/atom_node/src/new.rs",
            "tests/with space.js"
        ]
    );
}

#[test]
fn plan_changed_node_selects_node_and_cli() {
    let ws = sample_workspace();
    let map = sample_map();
    let plan = plan_changed(&ws, &map, &changed(&["crates/atom_node/src/lib.rs"]));
    assert_eq!(
        plan.crates,
        vec!["atom_cli".to_string(), "atom_node".to_string()]
    );
    assert_eq!(
        plan.t262_filters,
        vec!["language/module-code/parse-err".to_string()]
    );
    assert!(plan.notes.is_empty());
    assert!(!plan.crates.contains(&"atom_vm".to_string()));
    assert!(!plan.crates.contains(&"atom_gc".to_string()));
}

#[test]
fn plan_changed_node_js_selects_node_and_cli() {
    let ws = sample_workspace();
    let map = sample_map();
    let plan = plan_changed(&ws, &map, &changed(&["js/node/internal/fs.mjs"]));
    assert_eq!(
        plan.crates,
        vec!["atom_cli".to_string(), "atom_node".to_string()]
    );
}

#[test]
fn plan_changed_gc_selects_dependents() {
    let ws = sample_workspace();
    let map = sample_map();
    let plan = plan_changed(&ws, &map, &changed(&["crates/atom_gc/src/lib.rs"]));
    let expected = vec![
        "atom_builtins",
        "atom_cli",
        "atom_gc",
        "atom_interp",
        "atom_jit",
        "atom_napi",
        "atom_node",
        "atom_objects",
        "atom_runtime",
        "atom_vm",
    ];
    assert_eq!(plan.crates, expected);
    // atom_node está no fechamento e o mapa de exemplo liga a pasta de módulos a ele.
    assert_eq!(
        plan.t262_filters,
        vec!["language/module-code/parse-err".to_string()]
    );
}

#[test]
fn real_workspace_graph_matches_expected_closure() {
    let root = workspace::find_root();
    let ws = workspace::load_workspace(&root);
    let names = ws.names();
    assert_eq!(names.len(), 15, "14 crates + xtask: {names:?}");
    assert!(names.contains(&"atom_cli".to_string()));
    let closure = ws.reverse_closure(&["atom_gc".to_string()]);
    assert_eq!(
        closure,
        vec![
            "atom_builtins",
            "atom_cli",
            "atom_gc",
            "atom_interp",
            "atom_jit",
            "atom_napi",
            "atom_node",
            "atom_objects",
            "atom_runtime",
            "atom_vm",
        ]
    );
    let node_only = ws.reverse_closure(&["atom_node".to_string()]);
    assert_eq!(
        node_only,
        vec!["atom_cli".to_string(), "atom_node".to_string()]
    );
}

#[test]
fn real_map_keeps_node_and_cli_and_gc_broad() {
    let root = workspace::find_root();
    let ws = workspace::load_workspace(&root);
    let map = workspace::load_test_map(&root);
    let node = plan_changed(&ws, &map, &changed(&["crates/atom_node/src/lib.rs"]));
    assert_eq!(
        node.crates,
        vec!["atom_cli".to_string(), "atom_node".to_string()]
    );
    assert!(!node.t262_filters.iter().any(|f| f == "built-ins/WeakRef"));

    let gc = plan_changed(&ws, &map, &changed(&["crates/atom_gc/src/lib.rs"]));
    assert!(gc.crates.contains(&"atom_gc".to_string()));
    assert!(gc.crates.contains(&"atom_vm".to_string()));
    assert!(!gc.crates.contains(&"atom_parser".to_string()));
    assert!(gc.t262_filters.iter().any(|f| f == "built-ins/WeakRef"));
}

#[test]
fn plan_changed_docs_bench_and_ci_select_nothing() {
    let ws = sample_workspace();
    let map = sample_map();
    let plan = plan_changed(
        &ws,
        &map,
        &changed(&[
            "docs/STATUS.md",
            "bench/richards.js",
            ".github/workflows/ci.yml",
            "README.md",
            ".gitignore",
        ]),
    );
    assert!(plan.crates.is_empty());
    assert!(plan.t262_filters.is_empty());
    assert!(plan.notes.is_empty());
}

#[test]
fn plan_changed_fixtures_and_xtask() {
    let ws = sample_workspace();
    let map = sample_map();
    let plan = plan_changed(
        &ws,
        &map,
        &changed(&["tests/fixtures/parser/case1.js", "xtask/src/main.rs"]),
    );
    assert_eq!(
        plan.crates,
        vec![
            "atom_compiler".to_string(),
            "atom_parser".to_string(),
            "xtask".to_string()
        ]
    );
    assert_eq!(
        plan.t262_filters,
        vec![
            "language/literals/boolean".to_string(),
            "language/white-space".to_string()
        ]
    );

    let unmapped = plan_changed(&ws, &map, &changed(&["tests/fixtures/desconhecida/x.js"]));
    assert!(unmapped.crates.is_empty());
    assert_eq!(unmapped.notes.len(), 1);
    assert!(unmapped.notes[0].contains("tests/fixtures/desconhecida/x.js"));

    let readme = plan_changed(&ws, &map, &changed(&["tests/fixtures/README.md"]));
    assert!(readme.crates.is_empty());
    assert!(readme.notes.is_empty());
}

#[test]
fn plan_changed_root_manifest_and_test262_select_all_mapped() {
    let ws = sample_workspace();
    let map = sample_map();
    let plan = plan_changed(&ws, &map, &changed(&["Cargo.toml"]));
    assert_eq!(plan.crates, ws.names());
    assert_eq!(plan.t262_filters, map.all_test262_folders());

    let t262 = plan_changed(&ws, &map, &changed(&["tests/test262/harness/assert.js"]));
    assert!(t262.crates.is_empty());
    assert_eq!(t262.t262_filters, map.all_test262_folders());

    let map_change = plan_changed(&ws, &map, &changed(&["tests/map.toml"]));
    assert_eq!(map_change.crates, ws.names());
    assert_eq!(map_change.t262_filters, map.all_test262_folders());

    let allowlist = plan_changed(&ws, &map, &changed(&["tests/t262/allow-node.txt"]));
    assert!(allowlist.crates.is_empty());
    assert_eq!(allowlist.t262_filters, map.all_test262_folders());
}
