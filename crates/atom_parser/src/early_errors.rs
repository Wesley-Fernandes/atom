//! Early errors semânticos (FE-03) sobre `oxc_semantic`.
//!
//! O `oxc_parser` já rejeita os erros sintáticos imediatos; esta camada aplica
//! as regras estáticas adicionais antes de devolver a AST ao chamador:
//! redeclarações, `import`/`export` fora de módulo, `with`/`delete`/octal em
//! strict mode, labels inválidos, `super`, `new.target`, `import.meta`, campos
//! privados, `for..in`/`for..of` e restrições de classe.

use oxc_ast::AstKind;
use oxc_ast::ast::Program;
use oxc_semantic::{Semantic, SemanticBuilder};

use crate::SyntaxError;

/// Devolve o primeiro early error semântico do programa, se houver.
///
/// A posição vem do rótulo do diagnóstico do `oxc_semantic`, convertido pelo
/// mesmo caminho do parser para linha/coluna 1-based e offset em bytes UTF-8.
/// Depois das checagens do `oxc_semantic`, completa as colisões de ligações
/// `import` que a versão 0.75 não reporta (importação é léxica no módulo e não
/// pode conviver com `let`/`const`/`class`/`var`/`function` no mesmo escopo).
pub(crate) fn check_early_errors(source_text: &str, program: &Program<'_>) -> Option<SyntaxError> {
    let returned = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .build(program);
    if let Some(diagnostic) = returned.errors.first() {
        return Some(SyntaxError::from_diagnostic(source_text, diagnostic));
    }
    import_binding_conflict(source_text, &returned.semantic)
}

pub(crate) fn import_binding_conflict(
    source_text: &str,
    semantic: &Semantic<'_>,
) -> Option<SyntaxError> {
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();
    let root_scope = scoping.root_scope_id();
    for symbol_id in scoping.symbol_ids() {
        if scoping.symbol_scope_id(symbol_id) != root_scope {
            continue;
        }
        let declarations = scoping.symbol_redeclarations(symbol_id);
        if declarations.len() < 2 {
            continue;
        }
        let has_import = declarations.iter().any(|declaration| {
            matches!(
                nodes.kind(declaration.declaration),
                AstKind::ImportSpecifier(_)
                    | AstKind::ImportDefaultSpecifier(_)
                    | AstKind::ImportNamespaceSpecifier(_)
                    | AstKind::TSImportEqualsDeclaration(_)
            )
        });
        if !has_import {
            continue;
        }
        let latest = declarations
            .iter()
            .max_by_key(|declaration| declaration.span.start)?;
        let message = format!(
            "Identifier `{}` has already been declared",
            scoping.symbol_name(symbol_id)
        );
        return Some(SyntaxError::at_offset(
            source_text,
            message,
            latest.span.start as usize,
        ));
    }
    None
}
