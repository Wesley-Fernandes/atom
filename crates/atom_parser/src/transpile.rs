//! Transpilação TypeScript/TSX (FE-04) sobre `oxc_transformer` e `oxc_codegen`.
//!
//! O parse usa a mesma árvore do `oxc_parser`, a análise semântica fornece o
//! escopo para o transformador e o codegen devolve o JavaScript final junto com
//! o source map v3. Nenhum tipo do `oxc` sai desta camada: a API pública usa
//! apenas [`Transpiled`], [`Language`], [`SourceKind`] e [`SyntaxError`].

use std::path::Path;

use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{JsxOptions, JsxRuntime, Module, TransformOptions, Transformer};

use crate::{SourceKind, SyntaxError, early_errors};

/// Linguagem do código-fonte aceita por [`transpile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// TypeScript sem JSX (`.ts`, `.mts`, `.cts`).
    TypeScript,
    /// TypeScript com JSX (`.tsx`).
    Tsx,
}

impl Language {
    const fn source_type(self, kind: SourceKind) -> SourceType {
        let module = matches!(kind, SourceKind::Module);
        match self {
            Self::TypeScript => SourceType::ts().with_module(module),
            Self::Tsx => SourceType::tsx().with_module(module),
        }
    }
}

/// Resultado de [`transpile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transpiled {
    /// JavaScript gerado, sem anotações de tipo, enums, namespaces ou JSX.
    pub code: String,
    /// Source map v3 em JSON, com o fonte original em `sourcesContent`.
    pub source_map: String,
}

/// Remove tipos, transforma `enum`, `namespace` e JSX, e gera source map.
///
/// Não há checagem de tipos: o transpilador remove a sintaxe TypeScript sem
/// validar atribuições, mas rejeita diagnósticos de parse, early errors
/// semânticos e erros estruturais do transformador. `source_path` é usado no
/// campo `sources` do source map (normalmente o nome do arquivo `.ts`/`.tsx`).
/// O JSX é compilado no runtime clássico (`React.createElement` e
/// `React.Fragment`), sem injetar imports automáticos.
///
/// # Errors
///
/// Devolve [`SyntaxError`] para o primeiro diagnóstico de parse, de early error
/// semântico ou de transformação, com a mesma conversão de linha/coluna UTF-16
/// e offset UTF-8 usada por [`crate::parse`].
pub fn transpile(
    source_text: &str,
    kind: SourceKind,
    language: Language,
    source_path: &Path,
) -> Result<Transpiled, SyntaxError> {
    let allocator = Allocator::default();
    let options = ParseOptions {
        parse_regular_expression: true,
        ..ParseOptions::default()
    };
    let returned = Parser::new(&allocator, source_text, language.source_type(kind))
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

    let mut program = returned.program;
    let semantic = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .with_excess_capacity(2.0)
        .build(&program);
    if let Some(diagnostic) = semantic.errors.first() {
        return Err(SyntaxError::from_diagnostic(source_text, diagnostic));
    }
    if let Some(error) = early_errors::import_binding_conflict(source_text, &semantic.semantic) {
        return Err(error);
    }
    let scoping = semantic.semantic.into_scoping();

    let transform_options = transform_options(kind);
    let transformed = Transformer::new(&allocator, source_path, &transform_options)
        .build_with_scoping(scoping, &mut program);
    if let Some(diagnostic) = transformed.errors.first() {
        return Err(SyntaxError::from_diagnostic(source_text, diagnostic));
    }

    let codegen_options = CodegenOptions {
        source_map_path: Some(source_path.to_path_buf()),
        ..CodegenOptions::default()
    };
    let generated = Codegen::new().with_options(codegen_options).build(&program);
    let Some(map) = generated.map else {
        return Err(SyntaxError::at_offset(
            source_text,
            "code generator produced no source map".to_string(),
            0,
        ));
    };

    Ok(Transpiled {
        code: generated.code,
        source_map: map.to_json_string(),
    })
}

fn transform_options(kind: SourceKind) -> TransformOptions {
    let jsx = JsxOptions {
        runtime: JsxRuntime::Classic,
        display_name_plugin: false,
        ..JsxOptions::default()
    };
    let mut options = TransformOptions {
        jsx,
        ..TransformOptions::default()
    };
    if kind == SourceKind::Module {
        options.env.module = Module::Esm;
    }
    options
}
