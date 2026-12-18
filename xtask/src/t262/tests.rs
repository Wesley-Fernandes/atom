//! Testes unitários do harness do test262 (metadados, variantes, filtros,
//! resultado do runner Node e allowlist monotônica).

use std::collections::BTreeSet;

use super::meta::{Metadata, Negative, parse_metadata};
use super::runner::{self, RunnerResult, TestCase, Variant};
use super::{find_regressions, matches_filter, merge_allowlist, normalize_filter};

#[test]
fn parse_metadata_lists_flags_includes_and_negative() {
    let source = r#"
// Copyright
/*---
esid: sec-boolean
description: >
  Teste com descricao multilinha
includes: [compareArray.js, propertyHelper.js]
flags: [onlyStrict, async]
features:
  - Symbol.iterator
  - BigInt
negative:
  phase: runtime
  type: TypeError
---*/
var x = 1;
"#;
    let meta = parse_metadata(source);
    assert_eq!(
        meta.includes,
        vec![
            "compareArray.js".to_string(),
            "propertyHelper.js".to_string()
        ]
    );
    assert_eq!(
        meta.flags,
        vec!["onlyStrict".to_string(), "async".to_string()]
    );
    assert_eq!(
        meta.features,
        vec!["Symbol.iterator".to_string(), "BigInt".to_string()]
    );
    assert_eq!(
        meta.negative,
        Some(Negative {
            phase: "runtime".into(),
            ty: "TypeError".into()
        })
    );
    assert!(meta.has_flag("async"));
    assert!(!meta.has_flag("module"));
    assert!(meta.has_feature("BigInt"));
}

#[test]
fn parse_metadata_flow_lists_and_negative_inline() {
    let source = "/*---\nflags: ['module']\nincludes: [assert.js]\nnegative: { phase: parse, type: SyntaxError }\n---*/\n";
    let meta = parse_metadata(source);
    assert_eq!(meta.flags, vec!["module".to_string()]);
    assert_eq!(meta.includes, vec!["assert.js".to_string()]);
    let negative = meta.negative.as_ref().expect("negative");
    assert_eq!(negative.phase, "parse");
    assert_eq!(negative.ty, "SyntaxError");

    let empty = parse_metadata("var semFrontmatter = true;");
    assert_eq!(empty, Metadata::default());
}

#[test]
fn variants_follow_flags() {
    let meta = |flags: &[&str]| {
        let list = flags
            .iter()
            .map(|f| format!("\"{f}\""))
            .collect::<Vec<_>>()
            .join(", ");
        parse_metadata(&format!("/*---\nflags: [{list}]\n---*/\n"))
    };
    assert_eq!(
        runner::variants_for(&meta(&[])),
        vec![Variant::Sloppy, Variant::Strict]
    );
    assert_eq!(
        runner::variants_for(&meta(&["onlyStrict"])),
        vec![Variant::Strict]
    );
    assert_eq!(
        runner::variants_for(&meta(&["noStrict"])),
        vec![Variant::Sloppy]
    );
    assert_eq!(
        runner::variants_for(&meta(&["module"])),
        vec![Variant::Module]
    );
    assert_eq!(runner::variants_for(&meta(&["raw"])), vec![Variant::Raw]);
    assert_eq!(
        runner::variants_for(&meta(&["module", "raw"])),
        vec![Variant::RawModule]
    );
    assert_eq!(
        runner::variants_for(&meta(&["async"])),
        vec![Variant::Sloppy, Variant::Strict]
    );
}

#[test]
fn normalize_filter_strips_prefix_and_trailing_slash() {
    assert_eq!(
        normalize_filter(".\\language\\statements\\try\\"),
        "language/statements/try"
    );
    assert_eq!(
        normalize_filter("./language/module-code"),
        "language/module-code"
    );
}

#[test]
fn filter_matches_by_path_prefix_not_by_substring() {
    assert!(matches_filter(
        "language/statements/labeled/tco.js",
        "language/statements/labeled"
    ));
    assert!(matches_filter(
        "language/statements/labeled/tco.js",
        "language/statements/labeled/tco.js"
    ));
    assert!(!matches_filter(
        "annexB/language/statements/labeled/function-declaration.js",
        "language/statements/labeled"
    ));
    assert!(!matches_filter(
        "language/literals/booleans/x.js",
        "language/literals/boolean"
    ));
    assert!(!matches_filter("qualquer/coisa.js", ""));
}

#[test]
fn runner_output_parsing_handles_escapes() {
    let stdout = "ruido\nT262_RESULT:{\"status\":\"fail\",\"phase\":\"runtime\",\"name\":\"TypeError\",\"message\":\"linha 1\\n\\\"aspas\\\" \\\\ fim\"}\n";
    let parsed = runner::parse_runner_output(stdout).expect("resultado");
    assert_eq!(parsed.status, "fail");
    assert_eq!(parsed.phase, "runtime");
    assert_eq!(parsed.name, "TypeError");
    assert_eq!(parsed.message, "linha 1\n\"aspas\" \\ fim");
    assert!(runner::parse_runner_output("sem resultado").is_none());
}

fn case_with_negative(negative: Option<Negative>) -> TestCase {
    TestCase {
        rel: "language/teste.js".to_string(),
        path: std::path::PathBuf::from("tests/test262/test/language/teste.js"),
        meta: Metadata {
            negative,
            ..Metadata::default()
        },
    }
}

fn runner_result(status: &str, phase: &str, name: &str) -> RunnerResult {
    RunnerResult {
        status: status.to_string(),
        phase: phase.to_string(),
        name: name.to_string(),
        message: "mensagem".to_string(),
    }
}

#[test]
fn negative_expectations_match_phase_and_type() {
    let no_negative = case_with_negative(None);
    assert!(runner::evaluate_result(&no_negative, &runner_result("pass", "", "")).is_ok());
    assert!(
        runner::evaluate_result(&no_negative, &runner_result("fail", "runtime", "TypeError"))
            .is_err()
    );

    let expected = case_with_negative(Some(Negative {
        phase: "runtime".into(),
        ty: "TypeError".into(),
    }));
    assert!(
        runner::evaluate_result(&expected, &runner_result("fail", "runtime", "TypeError")).is_ok()
    );
    assert!(runner::evaluate_result(&expected, &runner_result("pass", "", "")).is_err());
    assert!(
        runner::evaluate_result(&expected, &runner_result("fail", "parse", "SyntaxError")).is_err()
    );
    assert!(
        runner::evaluate_result(&expected, &runner_result("fail", "runtime", "RangeError"))
            .is_err()
    );
}

#[test]
fn allowlist_only_grows() {
    let existing: BTreeSet<String> = ["a/ja passa.js".to_string(), "b/tambem.js".to_string()]
        .into_iter()
        .collect();
    let passed = vec!["b/tambem.js".to_string(), "c/novo.js".to_string()];

    let (updated, added) = merge_allowlist(&existing, &passed);
    assert_eq!(added, 1);
    assert_eq!(updated.len(), 3);
    // Os antigos continuam, inclusive os que não participaram desta execução.
    assert!(updated.contains("a/ja passa.js"));
    assert!(updated.contains("b/tambem.js"));
    assert!(updated.contains("c/novo.js"));
    // A entrada original não é modificada.
    assert_eq!(existing.len(), 2);

    let (same, added_again) = merge_allowlist(&updated, &passed);
    assert_eq!(added_again, 0);
    assert_eq!(same, updated);
}

#[test]
fn allowlist_regressions_are_detected() {
    let existing: BTreeSet<String> = ["a/ja passa.js".to_string(), "b/tambem.js".to_string()]
        .into_iter()
        .collect();
    let failed = vec![
        ("a/ja passa.js".to_string(), "erro".to_string()),
        ("c/novo.js".to_string(), "erro esperado".to_string()),
    ];
    let regressions = find_regressions(&failed, &existing);
    assert_eq!(regressions.len(), 1);
    assert_eq!(regressions[0].0, "a/ja passa.js");
}
