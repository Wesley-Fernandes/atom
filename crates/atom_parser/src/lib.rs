//! Front-end JavaScript/TypeScript do ATOM sobre `oxc_parser`, `oxc_semantic` e `oxc_transformer` (FE-01 a FE-04).
//!
//! A FE-01 expõe o parse de script clássico e de módulo ECMAScript. Erros do
//! `oxc` são convertidos para [`SyntaxError`] com linha e coluna 1-based (coluna
//! em unidades UTF-16, como no Node/V8) e offset em bytes UTF-8. A FE-02 expõe
//! a análise de escopo própria (`analyze_scopes`), a FE-03 rejeita os early
//! errors semânticos no próprio [`parse`], via `oxc_semantic`, e a FE-04 expõe
//! [`transpile`] para remover tipos TypeScript/TSX e transformar `enum`,
//! `namespace` e JSX com source map.

use std::fmt;

use oxc_diagnostics::OxcDiagnostic;
use oxc_parser::{ParseOptions, Parser};
use oxc_span::SourceType;

pub use oxc_allocator::Allocator;
pub use oxc_ast::ast::Program;
pub use oxc_span::Span;
pub use oxc_syntax::module_record::ModuleRecord;

mod early_errors;
mod scope;
pub use scope::{
    Binding, BindingId, BindingKind, Reference, Scope, ScopeAnalysis, ScopeId, ScopeKind,
    analyze_scopes,
};
mod transpile;
pub use transpile::{Language, Transpiled, transpile};

/// Tipo de código-fonte aceito pelo parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Script clássico (sem strict mode implícito); `import`/`export` no topo
    /// são registrados no `ModuleRecord` pelo parser e rejeitados como early
    /// error na camada semântica (FE-03).
    Script,
    /// Módulo ECMAScript (ESM), com strict mode implícito.
    Module,
}

impl SourceKind {
    const fn source_type(self) -> SourceType {
        match self {
            Self::Script => SourceType::cjs(),
            Self::Module => SourceType::mjs(),
        }
    }
}

/// Resultado de um parse bem-sucedido.
pub struct Parsed<'a> {
    /// AST do programa, alocada na arena do chamador.
    pub program: Program<'a>,
    /// Registro do módulo com importações e exportações coletadas pelo parser.
    pub module_record: ModuleRecord<'a>,
}

/// Erro de sintaxe devolvido pelo front-end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    /// Mensagem original do diagnóstico.
    pub message: String,
    /// Linha do erro (1-based).
    pub line: u32,
    /// Coluna do erro em unidades UTF-16 (1-based).
    pub column: u32,
    /// Deslocamento em bytes UTF-8 a partir do início da fonte.
    pub offset: u32,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} ({}:{})",
            self.message, self.line, self.column
        )
    }
}

impl std::error::Error for SyntaxError {}

impl SyntaxError {
    fn from_diagnostic(source_text: &str, diagnostic: &OxcDiagnostic) -> Self {
        let label_offset = diagnostic
            .labels
            .as_ref()
            .and_then(|labels| {
                labels
                    .iter()
                    .find(|label| label.primary())
                    .or_else(|| labels.first())
            })
            .map_or(0, |label| label.offset());
        Self::at_offset(source_text, diagnostic.message.to_string(), label_offset)
    }

    fn at_offset(source_text: &str, message: String, byte_offset: usize) -> Self {
        let mut offset = byte_offset.min(source_text.len());
        while offset > 0 && !source_text.is_char_boundary(offset) {
            offset -= 1;
        }
        let (line, column) = line_column(source_text, offset);
        Self {
            message,
            line,
            column,
            offset: u32::try_from(offset).unwrap_or(u32::MAX),
        }
    }
}

/// Faz o parse de `source_text` como script ou módulo conforme `kind`.
///
/// A AST e o [`ModuleRecord`] ficam emprestados da arena `allocator` e do
/// texto-fonte; ambos precisam viver enquanto [`Parsed`] for usado.
///
/// # Errors
///
/// Devolve o primeiro diagnóstico do parser como [`SyntaxError`], um erro
/// interno se o parser abortar sem diagnóstico, ou o primeiro early error
/// semântico detectado pelo `oxc_semantic`.
pub fn parse<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    kind: SourceKind,
) -> Result<Parsed<'a>, SyntaxError> {
    let options = ParseOptions {
        parse_regular_expression: true,
        ..ParseOptions::default()
    };
    let returned = Parser::new(allocator, source_text, kind.source_type())
        .with_options(options)
        .parse();

    if let Some(diagnostic) = returned.errors.first() {
        return Err(SyntaxError::from_diagnostic(source_text, diagnostic));
    }
    if returned.panicked {
        return Err(SyntaxError::at_offset(
            source_text,
            "parser aborted without a diagnostic".to_string(),
            0,
        ));
    }
    if let Some(error) = early_errors::check_early_errors(source_text, &returned.program) {
        return Err(error);
    }

    Ok(Parsed {
        program: returned.program,
        module_record: returned.module_record,
    })
}

/// Faz o parse de `source_text` como script clássico.
///
/// # Errors
///
/// Devolve [`SyntaxError`] se houver erro de sintaxe ou de expressão regular.
pub fn parse_script<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
) -> Result<Parsed<'a>, SyntaxError> {
    parse(allocator, source_text, SourceKind::Script)
}

/// Faz o parse de `source_text` como módulo ECMAScript (ESM).
///
/// # Errors
///
/// Devolve [`SyntaxError`] se houver erro de sintaxe ou de expressão regular.
pub fn parse_module<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
) -> Result<Parsed<'a>, SyntaxError> {
    parse(allocator, source_text, SourceKind::Module)
}

/// Converte um offset em bytes UTF-8 para linha e coluna (ambas 1-based).
///
/// Linhas reconhecem LF, CR, CRLF (contado uma vez), U+2028 e U+2029. A coluna
/// é contada em unidades UTF-16 desde o início da linha.
fn line_column(source_text: &str, offset: usize) -> (u32, u32) {
    let mut line: u32 = 1;
    let mut column: u32 = 1;
    let mut chars = source_text.char_indices().peekable();
    while let Some((index, character)) = chars.next() {
        if index >= offset {
            break;
        }
        match character {
            '\r' => {
                if let Some(&(next_index, '\n')) = chars.peek() {
                    if next_index < offset {
                        chars.next();
                    } else {
                        break;
                    }
                }
                line = line.saturating_add(1);
                column = 1;
            }
            '\n' | '\u{2028}' | '\u{2029}' => {
                line = line.saturating_add(1);
                column = 1;
            }
            _ => column = column.saturating_add(character.len_utf16() as u32),
        }
    }
    (line, column)
}

#[cfg(test)]
mod early_error_tests;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod typescript_error_tests;
#[cfg(test)]
mod typescript_tests;
