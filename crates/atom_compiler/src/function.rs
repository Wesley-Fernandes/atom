//! Compilação de funções, arrows, parâmetros e corpo da função.

use std::rc::Rc;

use atom_bytecode::{FunctionInfo, Op};
use oxc_ast::ast::*;

use crate::context::{CResult, CompileError, Compiler};
use crate::scope_info::BindingLoc;
use crate::{FnKind, pattern::DeclKind};

impl<'b, 'a> Compiler<'b, 'a> {
    /// Compila uma declaração/expressão de função.
    pub fn compile_function(
        &mut self,
        func: &'b Function<'a>,
        kind: FnKind,
    ) -> CResult<Rc<FunctionInfo>> {
        let name = func
            .id
            .as_ref()
            .map(|id| id.name.as_str().to_string())
            .unwrap_or_else(|| "<anonymous>".to_string());
        let body = func.body.as_deref();
        let strict = self.strict
            || matches!(
                kind,
                FnKind::Method | FnKind::Constructor | FnKind::DerivedConstructor
            )
            || body.is_some_and(|body| has_use_strict(&body.directives));
        let mut inner = Compiler::new(&name, self.source, strict);
        inner.in_function = true;
        inner.in_generator = func.generator || func.r#async;
        inner.lower_await = func.r#async;
        inner.builder.is_generator = func.generator || func.r#async;
        inner.builder.is_async = func.r#async;
        inner.builder.is_arrow = kind == FnKind::Arrow;
        inner.builder.is_constructor =
            matches!(kind, FnKind::Constructor | FnKind::DerivedConstructor);
        inner.builder.is_derived_constructor = kind == FnKind::DerivedConstructor;
        inner.builder.is_named_expression = kind == FnKind::Expression && func.id.is_some();
        let param_count = func.params.items.len() + usize::from(func.params.rest.is_some());
        inner.builder.param_count = u16::try_from(param_count).unwrap_or(u16::MAX);
        inner.scope_ctx = self.scope_ctx.clone();
        inner.slot_excluded = self.slot_excluded;
        inner.attach_function_scope(func.span, false);
        if kind == FnKind::Expression
            && let Some(id) = &func.id
            && let Some(ctx) = inner.scope_ctx.clone()
            && let Some(scope) = inner.unit_scope
            && let Some(binding) = ctx.binding_in_scope_by_name(scope, id.name.as_str())
            && ctx.binding(binding).kind == atom_parser::BindingKind::Function
            && ctx.binding(binding).scope == scope
        {
            // Nome de expressão de função nomeada fica no ambiente por nome
            // (declarado por `push_js_call` no func_env).
            inner.slot_excluded = Some(binding);
        }
        inner.emit_local_initializers();
        let statements: &'b [Statement<'a>] = match body {
            Some(body) => &body.statements,
            None => &[],
        };
        inner.compile_parameters(&func.params)?;
        inner.compile_function_prologue(statements)?;
        for statement in statements {
            inner.compile_stmt(statement)?;
        }
        inner.emit_at(Op::LoadUndefined, &[]);
        inner.emit_at(Op::Return, &[]);
        let exceptions = inner.seal_exceptions();
        inner.apply_unit_flags();
        Ok(Rc::new(inner.builder.finish(exceptions)))
    }

    /// Compila uma arrow function.
    pub fn compile_arrow(
        &mut self,
        arrow: &'b ArrowFunctionExpression<'a>,
    ) -> CResult<Rc<FunctionInfo>> {
        let strict = self.strict || has_use_strict(&arrow.body.directives);
        let mut inner = Compiler::new("<arrow>", self.source, strict);
        inner.in_function = true;
        inner.in_generator = arrow.r#async;
        inner.lower_await = arrow.r#async;
        inner.builder.is_generator = arrow.r#async;
        inner.builder.is_async = arrow.r#async;
        inner.builder.is_arrow = true;
        let param_count = arrow.params.items.len() + usize::from(arrow.params.rest.is_some());
        inner.builder.param_count = u16::try_from(param_count).unwrap_or(u16::MAX);
        inner.scope_ctx = self.scope_ctx.clone();
        inner.slot_excluded = self.slot_excluded;
        inner.attach_function_scope(arrow.span, true);
        inner.emit_local_initializers();
        inner.compile_parameters(&arrow.params)?;
        if arrow.expression {
            let expression = match arrow.body.statements.first() {
                Some(Statement::ExpressionStatement(stmt)) => Some(&stmt.expression),
                _ => None,
            };
            let expression = expression
                .ok_or_else(|| CompileError::new("corpo de arrow em expressão não encontrado"))?;
            inner.compile_function_prologue(&arrow.body.statements[..0])?;
            inner.compile_expr(expression)?;
            inner.emit_finallys(0)?;
            inner.emit_at(Op::Return, &[]);
        } else {
            inner.compile_function_prologue(&arrow.body.statements)?;
            for statement in &arrow.body.statements {
                inner.compile_stmt(statement)?;
            }
            inner.emit_at(Op::LoadUndefined, &[]);
            inner.emit_at(Op::Return, &[]);
        }
        let exceptions = inner.seal_exceptions();
        inner.apply_unit_flags();
        Ok(Rc::new(inner.builder.finish(exceptions)))
    }

    fn compile_parameters(&mut self, params: &'b FormalParameters<'a>) -> CResult<()> {
        let mut names = Vec::new();
        for param in &params.items {
            crate::context::collect_binding_names(&param.pattern, &mut names);
        }
        if let Some(rest) = &params.rest {
            crate::context::collect_binding_names(&rest.argument, &mut names);
        }
        for name in names {
            if self.binding_in_unit_loc(&name).is_some() {
                continue;
            }
            let index = self.name(&name);
            self.emit_at(Op::DeclareVar, &[index]);
        }
        for (index, param) in params.items.iter().enumerate() {
            let index = u16::try_from(index).map_err(|_| CompileError::new("parâmetros demais"))?;
            self.emit_at(Op::LoadArg, &[u32::from(index)]);
            self.bind_pattern(&param.pattern)?;
        }
        if let Some(rest) = &params.rest {
            let start = u16::try_from(params.items.len())
                .map_err(|_| CompileError::new("parâmetros demais"))?;
            self.emit_at(Op::RestArgs, &[u32::from(start)]);
            self.bind_pattern(&rest.argument)?;
        }
        Ok(())
    }

    /// Prólogo do corpo: `var` içado, lexicais do topo e funções declaradas.
    pub fn compile_function_prologue(&mut self, statements: &'b [Statement<'a>]) -> CResult<()> {
        let mut vars = Vec::new();
        crate::stmt::collect_var_names(statements, &mut vars);
        for name in vars {
            match self.binding_in_unit_loc(&name) {
                Some(BindingLoc::Reg(_)) => continue,
                Some(BindingLoc::Slot(slot)) => {
                    self.emit_at(Op::LoadUndefined, &[]);
                    self.emit_at(
                        Op::InitSlot,
                        &[u32::from(slot.key), u32::from(slot.slot)],
                    );
                }
                None => {
                    let index = self.name(&name);
                    self.emit_at(Op::DeclareVar, &[index]);
                }
            }
        }
        for statement in statements {
            match statement {
                Statement::VariableDeclaration(decl) => match decl.kind {
                    VariableDeclarationKind::Let
                    | VariableDeclarationKind::Const
                    | VariableDeclarationKind::Using
                    | VariableDeclarationKind::AwaitUsing => {
                        let kind = if decl.kind == VariableDeclarationKind::Let {
                            DeclKind::Let
                        } else {
                            DeclKind::Const
                        };
                        for declarator in &decl.declarations {
                            self.declare_pattern(&declarator.id, kind)?;
                        }
                    }
                    VariableDeclarationKind::Var => {}
                },
                Statement::ClassDeclaration(class) => {
                    if let Some(id) = &class.id {
                        let index = self.name(id.name.as_str());
                        self.emit_at(Op::DeclareLet, &[index]);
                    }
                }
                _ => {}
            }
        }
        for statement in statements {
            if let Statement::FunctionDeclaration(func) = statement {
                if func.body.is_none() {
                    continue;
                }
                if let Some(id) = &func.id {
                    let name = id.name.as_str().to_string();
                    let loc = self.binding_decl_loc(id.span);
                    if loc.is_none() {
                        let index = self.name(&name);
                        self.emit_at(Op::DeclareVar, &[index]);
                    }
                    let info = self.compile_function(func, FnKind::Normal)?;
                    let function_index = self.builder.add_function(info);
                    self.emit_at(Op::CreateClosure, &[function_index]);
                    if let Some(loc) = loc {
                        self.emit_init_binding(loc);
                    } else {
                        let index = self.name(&name);
                        self.emit_at(Op::InitName, &[index]);
                    }
                }
            }
        }
        Ok(())
    }
}

fn has_use_strict(directives: &[Directive<'_>]) -> bool {
    directives
        .iter()
        .any(|directive| directive.directive.as_str() == "use strict")
}
