//! Testes da FE-01: parse de script e módulo e conversão de erros para `SyntaxError`.

use super::*;

fn parse_error(source: &str, kind: SourceKind) -> SyntaxError {
    let allocator = Allocator::default();
    match parse(&allocator, source, kind) {
        Ok(_) => panic!("esperava erro de sintaxe para {source:?}"),
        Err(error) => error,
    }
}

#[test]
fn script_parses_and_keeps_source_type() {
    let allocator = Allocator::default();
    let parsed = parse_script(&allocator, "let x = 1 + 2; x;").expect("script válido");
    assert_eq!(parsed.program.body.len(), 2);
    assert!(parsed.program.source_type.is_script());
    assert!(!parsed.module_record.has_module_syntax);
}

#[test]
fn module_parses_imports_and_exports() {
    let allocator = Allocator::default();
    let source = "import { x } from \"mod\";\nexport const y = x;\n";
    let parsed = parse_module(&allocator, source).expect("módulo válido");
    assert_eq!(parsed.program.body.len(), 2);
    assert!(parsed.program.source_type.is_module());
    assert!(parsed.module_record.has_module_syntax);
    assert_eq!(parsed.module_record.import_entries.len(), 1);
    assert_eq!(parsed.module_record.local_export_entries.len(), 1);
    assert_eq!(parsed.module_record.requested_modules.len(), 1);
}

#[test]
fn source_kind_dispatches_script_and_module() {
    let allocator = Allocator::default();
    assert!(parse(&allocator, "var a = 1;", SourceKind::Script).is_ok());
    assert!(parse(&allocator, "export const a = 1;", SourceKind::Module).is_ok());
    assert!(parse(&allocator, "await 1;", SourceKind::Module).is_ok());
    assert!(parse(&allocator, "await 1;", SourceKind::Script).is_err());
    assert!(parse(&allocator, "<!-- comentário\n1;", SourceKind::Script).is_ok());
    assert!(parse(&allocator, "<!-- comentário\n1;", SourceKind::Module).is_err());
    assert!(parse(&allocator, "return;", SourceKind::Module).is_err());
}

#[test]
fn script_rejects_module_context_syntax_with_position() {
    let error = parse_error("await 1;", SourceKind::Script);
    assert_eq!(error.line, 1);
    assert!(error.column >= 1);
    assert!(!error.message.is_empty());

    let error = parse_error("<!-- comentário\n1;", SourceKind::Module);
    assert_eq!((error.line, error.column), (1, 1));
    assert!(!error.message.is_empty());
}

#[test]
fn script_rejects_module_declarations_as_early_errors() {
    // O `oxc_parser` aceita e registra sintaxe de módulo em script; a camada
    // semântica (`check_module_declaration`) rejeita como early error (FE-03).
    for (source, expected_offset) in [
        ("import x from \"y\";", 0),
        ("export const x = 1;", 0),
        ("const a = 1;\nexport { a };", 13),
    ] {
        let error = parse_error(source, SourceKind::Script);
        assert_eq!(error.offset, expected_offset, "fonte: {source:?}");
        assert!(
            error.message.contains("outside a module"),
            "mensagem: {}",
            error.message
        );
    }

    let allocator = Allocator::default();
    let parsed = parse_module(&allocator, "import x from \"y\";\nexport { x };\n")
        .expect("módulo deve aceitar import/export");
    assert!(parsed.module_record.has_module_syntax);
}

#[test]
fn module_rejects_top_level_return() {
    let error = parse_error("return;", SourceKind::Module);
    assert_eq!((error.line, error.column), (1, 1));
    assert!(!error.message.is_empty());
}

#[test]
fn syntax_error_reports_line_column_and_byte_offset() {
    let error = parse_error("let a = 1;\nconst = 2;", SourceKind::Script);
    assert_eq!(error.line, 2);
    assert_eq!(error.column, 7);
    assert_eq!(error.offset, 17);
    assert!(
        error.message.contains("Unexpected token"),
        "mensagem: {}",
        error.message
    );
    let display = error.to_string();
    assert!(display.contains("2:7"), "display: {display}");
}

#[test]
fn column_is_counted_in_utf16_units() {
    let error = parse_error("'😀'; const = 1;", SourceKind::Script);
    assert_eq!((error.line, error.column), (1, 13));
    assert_eq!(error.offset, 14);
}

#[test]
fn line_counts_all_ecmascript_line_terminators() {
    for source in [
        "a\nconst = 1;",
        "a\rconst = 1;",
        "a\r\nconst = 1;",
        "a\u{2028}const = 1;",
        "a\u{2029}const = 1;",
    ] {
        let error = parse_error(source, SourceKind::Script);
        assert_eq!((error.line, error.column), (2, 7), "fonte: {source:?}");
    }
}

#[test]
fn tab_counts_as_one_utf16_unit_in_column() {
    let error = parse_error("\tconst = 1;", SourceKind::Script);
    assert_eq!((error.line, error.column), (1, 8));
}

#[test]
fn multiline_error_after_astral_character_line() {
    let error = parse_error("const s = '😀';\nconst = 1;", SourceKind::Script);
    assert_eq!((error.line, error.column), (2, 7));
}

#[test]
fn invalid_regular_expression_is_reported() {
    // `oxc` aponta para o `(` (offset 11, coluna 12); o V8 destaca o início da regex.
    let error = parse_error("const r = /(/;", SourceKind::Script);
    assert_eq!((error.line, error.column, error.offset), (1, 12, 11));
    assert!(!error.message.is_empty());
}

#[test]
fn empty_source_parses_in_both_modes() {
    for kind in [SourceKind::Script, SourceKind::Module] {
        let allocator = Allocator::default();
        let parsed = parse(&allocator, "", kind).expect("fonte vazia");
        assert!(parsed.program.body.is_empty());
    }
}

#[test]
fn malformed_inputs_return_syntax_errors_with_valid_positions() {
    let sources = [
        "const = ;",
        "if (",
        "let a = 'texto sem fim",
        "/* comentário sem fim",
        "function (",
        "class {",
        "`template ${",
        "\0",
        "const r = /[/;",
    ];
    for source in sources {
        for kind in [SourceKind::Script, SourceKind::Module] {
            let error = parse_error(source, kind);
            assert!(
                error.line >= 1 && error.column >= 1,
                "{source:?}: {error:?}"
            );
            let offset = usize::try_from(error.offset).unwrap_or(usize::MAX);
            assert!(offset <= source.len(), "{source:?}: {error:?}");
            assert!(!error.message.is_empty(), "{source:?}: {error:?}");
        }
    }
}

#[test]
fn fixture_script_parses() {
    let allocator = Allocator::default();
    let parsed = parse_script(
        &allocator,
        include_str!("../../../tests/fixtures/parser/script.js"),
    )
    .expect("fixture de script deve parsear");
    assert!(!parsed.program.body.is_empty());
    assert!(parsed.program.source_type.is_script());
    assert!(!parsed.module_record.has_module_syntax);
}

#[test]
fn fixture_module_parses() {
    let allocator = Allocator::default();
    let parsed = parse_module(
        &allocator,
        include_str!("../../../tests/fixtures/parser/module.mjs"),
    )
    .expect("fixture de módulo deve parsear");
    assert!(parsed.program.source_type.is_module());
    assert!(parsed.module_record.has_module_syntax);
    assert!(!parsed.module_record.import_entries.is_empty());
    assert!(!parsed.module_record.local_export_entries.is_empty());
}

#[test]
fn fixture_error_location_matches_node() {
    let error = parse_error(
        include_str!("../../../tests/fixtures/parser/error-location.js"),
        SourceKind::Script,
    );
    assert_eq!((error.line, error.column), (3, 7));
    assert_eq!(error.offset, 42);
}
