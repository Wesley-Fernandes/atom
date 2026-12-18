//! Testes da FE-02: escopos, locais, capturadas, TDZ, referências e snapshots.

use super::*;

fn analyze(source: &str, kind: SourceKind) -> ScopeAnalysis {
    let allocator = Allocator::default();
    let parsed = parse(&allocator, source, kind).expect("fonte deve parsear");
    analyze_scopes(&parsed.program)
}

fn bindings_named<'a>(analysis: &'a ScopeAnalysis, name: &str) -> Vec<&'a Binding> {
    analysis
        .bindings
        .iter()
        .filter(|binding| binding.name == name)
        .collect()
}

fn binding_named<'a>(analysis: &'a ScopeAnalysis, name: &str) -> &'a Binding {
    let matches = bindings_named(analysis, name);
    assert_eq!(matches.len(), 1, "esperava exatamente uma ligação {name:?}");
    matches[0]
}

fn references_named<'a>(analysis: &'a ScopeAnalysis, name: &str) -> Vec<&'a Reference> {
    analysis
        .references
        .iter()
        .filter(|reference| reference.name == name)
        .collect()
}

fn compare_snapshot(name: &str, analysis: &ScopeAnalysis, expected: &str) {
    let actual = analysis.to_string();
    assert_eq!(
        actual, expected,
        "snapshot de {name} divergiu; conteúdo atual:\n{actual}"
    );
}

#[test]
fn snapshot_scope_basic_script() {
    let analysis = analyze(
        include_str!("../../../tests/fixtures/parser/scope-basic.js"),
        SourceKind::Script,
    );
    compare_snapshot(
        "scope-basic.js",
        &analysis,
        include_str!("../../../tests/fixtures/parser/scope-basic.js.snap"),
    );
}

#[test]
fn snapshot_scope_module() {
    let analysis = analyze(
        include_str!("../../../tests/fixtures/parser/scope-module.mjs"),
        SourceKind::Module,
    );
    compare_snapshot(
        "scope-module.mjs",
        &analysis,
        include_str!("../../../tests/fixtures/parser/scope-module.mjs.snap"),
    );
}

#[test]
fn snapshot_scope_tdz() {
    let analysis = analyze(
        include_str!("../../../tests/fixtures/parser/scope-tdz.js"),
        SourceKind::Script,
    );
    compare_snapshot(
        "scope-tdz.js",
        &analysis,
        include_str!("../../../tests/fixtures/parser/scope-tdz.js.snap"),
    );
}

#[test]
fn bindings_distinguish_all_declaration_kinds() {
    let source = r#"
import padrao, { nome as apelido } from "mod";
import * as espaco from "mod";
var v = 1;
let l = 2;
const c = 3;
function f(p, ...resto) {
  try {
    throw p;
  } catch (erro) {
    erro;
  }
  for (let i = 0; i < 1; i++) {}
  return [p, resto];
}
class K {
  static {
    var estatico = 1;
    estatico;
  }
}
"#;
    let analysis = analyze(source, SourceKind::Module);
    let expected = [
        ("padrao", BindingKind::Import),
        ("apelido", BindingKind::Import),
        ("espaco", BindingKind::Import),
        ("v", BindingKind::Var),
        ("l", BindingKind::Let),
        ("c", BindingKind::Const),
        ("f", BindingKind::Function),
        ("p", BindingKind::Parameter),
        ("resto", BindingKind::Parameter),
        ("erro", BindingKind::CatchParameter),
        ("i", BindingKind::Let),
        ("K", BindingKind::Class),
        ("estatico", BindingKind::Var),
    ];
    for (name, kind) in expected {
        assert_eq!(binding_named(&analysis, name).kind, kind, "ligação {name}");
    }
    let estatico = binding_named(&analysis, "estatico");
    assert_eq!(
        analysis.scope(estatico.scope).kind,
        ScopeKind::ClassStaticBlock
    );
}

#[test]
fn using_declarations_are_classified_and_need_tdz() {
    let allocator = Allocator::default();
    let source = "using recurso = null;\nawait using assincrono = null;\n";
    let parsed = parse_module(&allocator, source).expect("using em módulo");
    let analysis = analyze_scopes(&parsed.program);
    for (name, kind) in [
        ("recurso", BindingKind::Using),
        ("assincrono", BindingKind::AwaitUsing),
    ] {
        let binding = binding_named(&analysis, name);
        assert_eq!(binding.kind, kind, "ligação {name}");
        assert!(binding.tdz, "ligação {name} deve exigir TDZ");
    }
}

#[test]
fn captured_marks_only_bindings_reached_by_nested_code() {
    let source = r#"
let topo = 0;
let capturada = 1;
function usa() {
  let interna = 2;
  const seta = () => interna + capturada;
  return seta;
}
function bloco() {
  let local = 1;
  {
    local += 1;
  }
  return local;
}
function estatica() {
  let externa = 1;
  class C {
    static {
      externa;
    }
  }
  return C;
}
function usaTopo() {
  return topo;
}
function campo() {
  let externaCampo = 1;
  class Campo {
    valor = externaCampo;
    outro = ((parametro) => parametro)(1);
  }
  return Campo;
}
function nomeClasse() {
  const ClasseExterna = class Interna {
    valor = Interna;
  };
  return ClasseExterna;
}
"#;
    let analysis = analyze(source, SourceKind::Script);
    let expected = [
        ("topo", true),
        ("capturada", true),
        ("usa", false),
        ("interna", true),
        ("seta", false),
        ("bloco", false),
        ("local", false),
        ("estatica", false),
        ("externa", true),
        ("C", false),
        ("usaTopo", false),
        ("Campo", false),
        ("externaCampo", true),
        ("parametro", false),
        ("ClasseExterna", false),
        ("Interna", true),
    ];
    for (name, captured) in expected {
        let binding = binding_named(&analysis, name);
        assert_eq!(binding.captured, captured, "capturada {name}");
    }
}

#[test]
fn tdz_flags_cover_block_bindings_parameters_and_catch() {
    let source = r#"
var v = 1;
function hoist() {}
function simples(x1) { return x1; }
function padrao(x2 = 1) { return x2; }
function destr({ a }) { return a; }
function resto(...r) { return r; }
try { throw 1; } catch (e) { e; }
try { throw {}; } catch ({ c }) { c; }
{
  let bloco;
  const fixo = 1;
  class Local {}
  bloco;
  fixo;
  Local;
}
"#;
    let analysis = analyze(source, SourceKind::Script);
    let expected = [
        ("v", false),
        ("hoist", false),
        ("x1", false),
        ("x2", true),
        ("a", true),
        ("r", true),
        ("e", false),
        ("c", true),
        ("bloco", true),
        ("fixo", true),
        ("Local", true),
    ];
    for (name, tdz) in expected {
        let binding = binding_named(&analysis, name);
        assert_eq!(binding.tdz, tdz, "TDZ de {name}");
    }
}

#[test]
fn references_record_access_modes_and_unresolved_names() {
    let source = "let x = 1;\nx = 2;\nx += y;\nx++;\ny;\n";
    let analysis = analyze(source, SourceKind::Script);
    let x_binding = binding_named(&analysis, "x");
    let x_refs = references_named(&analysis, "x");
    assert_eq!(x_refs.len(), 3);
    for reference in &x_refs {
        assert_eq!(reference.binding, Some(x_binding.id));
        assert_eq!(
            &source[reference.span.start as usize..reference.span.end as usize],
            "x"
        );
    }
    let modes: Vec<(bool, bool)> = x_refs
        .iter()
        .map(|reference| (reference.read, reference.write))
        .collect();
    assert_eq!(modes, vec![(false, true), (true, true), (true, true)]);

    let y_refs = references_named(&analysis, "y");
    assert_eq!(y_refs.len(), 2);
    for reference in &y_refs {
        assert_eq!(reference.binding, None);
        assert!(reference.read && !reference.write);
        assert_eq!(
            &source[reference.span.start as usize..reference.span.end as usize],
            "y"
        );
    }
}

#[test]
fn var_hoists_to_function_scope_while_let_stays_in_block() {
    let source = r#"
function f() {
  if (true) {
    var v = 1;
    let l = 2;
    l;
  }
  return v;
}
"#;
    let analysis = analyze(source, SourceKind::Script);
    let v = binding_named(&analysis, "v");
    let l = binding_named(&analysis, "l");
    let function_scope = analysis.scope(v.scope);
    assert_eq!(function_scope.kind, ScopeKind::Function);
    let block_scope = analysis.scope(l.scope);
    assert_eq!(block_scope.kind, ScopeKind::Block);
    assert_eq!(block_scope.parent, Some(function_scope.id));
    assert!(function_scope.bindings.contains(&v.id));
    assert!(!function_scope.bindings.contains(&l.id));
    assert!(block_scope.bindings.contains(&l.id));
    let refs_l = references_named(&analysis, "l");
    assert_eq!(refs_l.len(), 1);
    assert_eq!(refs_l[0].binding, Some(l.id));
}

#[test]
fn strict_mode_propagates_from_module_and_directives() {
    let module = analyze("export var a = 1;", SourceKind::Module);
    assert!(module.scopes.iter().all(|scope| scope.strict));

    let script = analyze(
        "function estrita() { 'use strict'; return 1; }\nfunction solta() { return 1; }",
        SourceKind::Script,
    );
    assert!(!script.scopes[0].strict);
    let functions: Vec<&Scope> = script
        .scopes
        .iter()
        .filter(|scope| scope.kind == ScopeKind::Function)
        .collect();
    assert_eq!(functions.len(), 2);
    assert!(functions[0].strict);
    assert!(!functions[1].strict);
}

#[test]
fn scope_tree_has_expected_kinds_and_parents() {
    let source = r#"
class C {
  static {
    let dentro = 1;
    dentro;
  }
  metodo() {
    const seta = () => 1;
    return seta();
  }
}
"#;
    let analysis = analyze(source, SourceKind::Script);
    let class_scope = analysis
        .scopes
        .iter()
        .find(|scope| scope.kind == ScopeKind::Class)
        .expect("escopo de classe");
    let static_block = analysis
        .scopes
        .iter()
        .find(|scope| scope.kind == ScopeKind::ClassStaticBlock)
        .expect("escopo de bloco estático");
    assert_eq!(static_block.parent, Some(class_scope.id));
    assert_eq!(class_scope.parent, Some(analysis.scopes[0].id));
    let dentro = binding_named(&analysis, "dentro");
    assert_eq!(dentro.scope, static_block.id);
    let seta = binding_named(&analysis, "seta");
    assert_eq!(analysis.scope(seta.scope).kind, ScopeKind::Function);
    assert!(
        analysis
            .scopes
            .iter()
            .any(|scope| scope.kind == ScopeKind::Arrow)
    );

    let basic = analyze(
        include_str!("../../../tests/fixtures/parser/scope-basic.js"),
        SourceKind::Script,
    );
    for kind in [
        ScopeKind::Program,
        ScopeKind::Function,
        ScopeKind::Arrow,
        ScopeKind::Block,
        ScopeKind::Class,
        ScopeKind::ClassStaticBlock,
        ScopeKind::Catch,
    ] {
        assert!(
            basic.scopes.iter().any(|scope| scope.kind == kind),
            "faltou escopo {kind}"
        );
    }
}

#[test]
fn annex_b_function_in_if_statement_binds_in_enclosing_var_scope() {
    let analysis = analyze(
        "if (true) { function dentro() {} }\nif (true) function anexo() { return 1; }\nanexo();\ndentro();",
        SourceKind::Script,
    );
    let anexo = binding_named(&analysis, "anexo");
    assert_eq!(anexo.kind, BindingKind::Function);
    assert_eq!(analysis.scope(anexo.scope).kind, ScopeKind::Program);
    let refs = references_named(&analysis, "anexo");
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].binding, Some(anexo.id));
    let dentro = binding_named(&analysis, "dentro");
    assert_eq!(analysis.scope(dentro.scope).kind, ScopeKind::Block);
}

#[test]
fn empty_source_has_only_root_scope() {
    let analysis = analyze("", SourceKind::Script);
    assert_eq!(analysis.scopes.len(), 1);
    let root = &analysis.scopes[0];
    assert_eq!(root.kind, ScopeKind::Program);
    assert_eq!(root.parent, None);
    assert!(!root.strict);
    assert!(root.bindings.is_empty());
    assert!(analysis.bindings.is_empty());
    assert!(analysis.references.is_empty());
}
