//! Compilador de AST/escopos para bytecode do ATOM (BC-03 em diante).
//!
//! Traduz a AST produzida por `atom_parser` para o bytecode de `atom_bytecode`:
//! literais, operadores e coerções, controle de fluxo, funções, closures, `this`,
//! `arguments`, classes/protótipos, destructuring, iteradores, geradores,
//! `async/await` (como geradores dirigidos pelo interpretador), módulos ES e
//! `with`/`eval`. Sem `unsafe`.

mod class;
mod context;
mod expr;
mod expr_extra;
mod expr_ops;
mod function;
mod module;
mod pattern;
mod scope_info;
mod stmt;
mod stmt_control;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use atom_bytecode::{FunctionInfo, Op};
use atom_parser::Allocator;
use oxc_ast::ast::{Expression, Program};

use context::{CResult, Compiler};
pub use context::{CompileError, LineIndex, number_to_string};

/// Tipo de função compilada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FnKind {
    /// Função comum (declaração).
    Normal,
    /// Expressão de função.
    Expression,
    /// Arrow function.
    Arrow,
    /// Método de objeto/classe.
    Method,
    /// Construtor base.
    Constructor,
    /// Construtor derivado (`extends`).
    DerivedConstructor,
}

/// Compila um script clássico para uma função executável.
///
/// # Errors
///
/// Devolve [`CompileError`] para erro de sintaxe ou construção não suportada.
pub fn compile_script(source: &str) -> Result<Rc<FunctionInfo>, CompileError> {
    let allocator = Allocator::default();
    let parsed = atom_parser::parse_script(&allocator, source)
        .map_err(|error| CompileError::new(error.to_string()))?;
    compile_program(&parsed.program, false)
}

/// Compila um módulo ES para uma função executável que devolve o objeto de
/// exportações.
///
/// # Errors
///
/// Devolve [`CompileError`] para erro de sintaxe ou construção não suportada.
pub fn compile_module(source: &str) -> Result<Rc<FunctionInfo>, CompileError> {
    let allocator = Allocator::default();
    let parsed = atom_parser::parse_module(&allocator, source)
        .map_err(|error| CompileError::new(error.to_string()))?;
    compile_program(&parsed.program, true)
}

/// Compila uma função já parseada (usada em testes e pelo VM).
pub fn compile_function_expression(source: &str) -> Result<Rc<FunctionInfo>, CompileError> {
    let allocator = Allocator::default();
    let parsed = atom_parser::parse_script(&allocator, source)
        .map_err(|error| CompileError::new(error.to_string()))?;
    let info = compile_program(&parsed.program, false)?;
    Ok(info)
}

fn compile_program<'b, 'a>(
    program: &'b Program<'a>,
    is_module: bool,
) -> Result<Rc<FunctionInfo>, CompileError> {
    let source = program.source_text;
    let strict = is_module
        || program
            .directives
            .iter()
            .any(|directive| directive.directive.as_str() == "use strict");
    let name = if is_module { "<module>" } else { "<global>" };
    let mut compiler: Compiler<'b, 'a> = Compiler::new(name, source, strict);
    compiler.is_module = is_module;
    compiler.builder.is_module = is_module;
    compiler.builder.strict = strict;
    let analysis = atom_parser::analyze_scopes(program);
    compiler.scope_ctx = Some(std::rc::Rc::new(scope_info::ScopeContext::new(
        analysis, source,
    )));
    compiler.setup_program_scope(is_module);
    compiler.emit_local_initializers();
    if is_module {
        compiler.compile_module_prologue()?;
    }
    compiler.compile_function_prologue(&program.body)?;
    for statement in &program.body {
        compiler.compile_stmt(statement)?;
    }
    if is_module {
        compiler.compile_module_epilogue()?;
    } else {
        compiler.emit_at(Op::LoadUndefined, &[]);
        compiler.emit_at(Op::Return, &[]);
    }
    let exceptions = compiler.seal_exceptions();
    Ok(Rc::new(compiler.builder.finish(exceptions)))
}

/// Compila o corpo de `eval`: devolve o valor da última expressão.
pub fn compile_eval(source: &str, strict: bool) -> Result<Rc<FunctionInfo>, CompileError> {
    let allocator = Allocator::default();
    let parsed = atom_parser::parse_script(&allocator, source)
        .map_err(|error| CompileError::new(error.to_string()))?;
    let program = &parsed.program;
    let strict = strict
        || program
            .directives
            .iter()
            .any(|directive| directive.directive.as_str() == "use strict");
    let mut compiler: Compiler<'_, '_> = Compiler::new("<eval>", source, strict);
    compiler.builder.strict = strict;
    compiler.compile_function_prologue(&program.body)?;
    let mut last_expression = false;
    let count = program.body.len();
    for (index, statement) in program.body.iter().enumerate() {
        if index + 1 == count
            && let oxc_ast::ast::Statement::ExpressionStatement(expression) = statement
        {
            compiler.compile_expr(&expression.expression)?;
            last_expression = true;
        } else {
            compiler.compile_stmt(statement)?;
        }
    }
    if !last_expression {
        compiler.emit_at(Op::LoadUndefined, &[]);
    }
    compiler.emit_at(Op::Return, &[]);
    let exceptions = compiler.seal_exceptions();
    Ok(Rc::new(compiler.builder.finish(exceptions)))
}

/// Compila uma função criada pelo construtor `Function`.
pub fn compile_function_source(
    params: &[String],
    body: &str,
) -> Result<Rc<FunctionInfo>, CompileError> {
    let source = format!(
        "(function anonymous({}) {{\n{}\n}})",
        params.join(", "),
        body
    );
    let allocator = Allocator::default();
    let parsed = atom_parser::parse_script(&allocator, &source)
        .map_err(|error| CompileError::new(error.to_string()))?;
    let mut compiler: Compiler<'_, '_> = Compiler::new("anonymous", &source, false);
    compiler.scope_ctx = Some(std::rc::Rc::new(scope_info::ScopeContext::new(
        atom_parser::analyze_scopes(&parsed.program),
        &source,
    )));
    let function = parsed
        .program
        .body
        .iter()
        .find_map(|statement| match statement {
            oxc_ast::ast::Statement::ExpressionStatement(expression) => {
                match &expression.expression {
                    Expression::ParenthesizedExpression(inner) => match &inner.expression {
                        Expression::FunctionExpression(function) => Some(function.as_ref()),
                        _ => None,
                    },
                    _ => None,
                }
            }
            _ => None,
        })
        .ok_or_else(|| CompileError::new("corpo de função inválido"))?;
    compiler.compile_function(function, FnKind::Expression)
}

/// Compila uma expressão isolada (usada por testes de operadores).
pub fn compile_expression(source: &str) -> Result<Rc<FunctionInfo>, CompileError> {
    let allocator = Allocator::default();
    let parsed = atom_parser::parse_script(&allocator, source)
        .map_err(|error| CompileError::new(error.to_string()))?;
    if parsed.program.body.len() != 1 {
        return Err(CompileError::new("esperado uma única expressão"));
    }
    let scope_ctx = std::rc::Rc::new(scope_info::ScopeContext::new(
        atom_parser::analyze_scopes(&parsed.program),
        source,
    ));
    let expression = parsed
        .program
        .body
        .first()
        .and_then(|statement| match statement {
            oxc_ast::ast::Statement::ExpressionStatement(stmt) => {
                Some(compile_expression_node(
                    source,
                    &stmt.expression,
                    Some(scope_ctx),
                ))
            }
            _ => None,
        })
        .ok_or_else(|| CompileError::new("esperado uma expressão"))??;
    Ok(expression)
}

fn compile_expression_node<'b, 'a>(
    source: &'a str,
    expression: &'b Expression<'a>,
    scope_ctx: Option<std::rc::Rc<scope_info::ScopeContext>>,
) -> CResult<Rc<FunctionInfo>> {
    let mut compiler: Compiler<'b, 'a> = Compiler::new("<expr>", source, false);
    compiler.scope_ctx = scope_ctx;
    compiler.compile_expr(expression)?;
    compiler.emit_at(Op::Return, &[]);
    let exceptions = compiler.seal_exceptions();
    Ok(Rc::new(compiler.builder.finish(exceptions)))
}
