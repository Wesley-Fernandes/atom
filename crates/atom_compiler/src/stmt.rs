//! Compilação de instruções: blocos, controle de fluxo, laços, `try` e
//! declarações.

use atom_bytecode::Op;
use oxc_ast::ast::*;
use oxc_span::GetSpan;

use crate::context::{CResult, CompileError, Compiler, ControlCtx};
use crate::pattern::DeclKind;

impl<'b, 'a> Compiler<'b, 'a> {
    /// Compila um bloco com escopo léxico próprio quando necessário.
    pub fn compile_block(&mut self, block: &'b BlockStatement<'a>) -> CResult<()> {
        let needs_env = self.block_needs_env(block.span);
        if needs_env {
            self.emit_scope_push_for_span(block.span);
            self.depth += 1;
        }
        self.predeclare_lexical(&block.body)?;
        self.hoist_functions(&block.body)?;
        for statement in &block.body {
            self.compile_stmt(statement)?;
        }
        if needs_env {
            self.emit_at(Op::PopScope, &[]);
            self.depth -= 1;
        }
        Ok(())
    }

    /// Declara nomes léxicos (`let`/`const`/`class`/função de bloco).
    pub fn predeclare_lexical(&mut self, statements: &'b [Statement<'a>]) -> CResult<()> {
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
                    if let Some(id) = &class.id
                        && self.binding_decl_loc(id.span).is_none()
                    {
                        let index = self.name(id.name.as_str());
                        self.emit_at(Op::DeclareLet, &[index]);
                    }
                }
                Statement::FunctionDeclaration(func) => {
                    if func.body.is_some()
                        && let Some(id) = &func.id
                        && self.binding_decl_loc(id.span).is_none()
                    {
                        let index = self.name(id.name.as_str());
                        self.emit_at(Op::DeclareLet, &[index]);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Inicializa declarações de função de um bloco (hoisting).
    pub fn hoist_functions(&mut self, statements: &'b [Statement<'a>]) -> CResult<()> {
        for statement in statements {
            if let Statement::FunctionDeclaration(func) = statement {
                if func.body.is_none() {
                    continue;
                }
                if let Some(id) = &func.id {
                    let loc = self.binding_decl_loc(id.span);
                    let info = self.compile_function(func, crate::FnKind::Normal)?;
                    let index = self.builder.add_function(info);
                    self.emit_at(Op::CreateClosure, &[index]);
                    if let Some(loc) = loc {
                        self.emit_init_binding(loc);
                    } else {
                        let name = self.name(id.name.as_str());
                        self.emit_at(Op::InitName, &[name]);
                    }
                }
            }
        }
        Ok(())
    }

    /// Compila uma instrução.
    pub fn compile_stmt(&mut self, statement: &'b Statement<'a>) -> CResult<()> {
        self.mark(statement.span());
        use Statement::*;
        match statement {
            EmptyStatement(_) | DebuggerStatement(_) => {}
            ExpressionStatement(stmt) => {
                self.compile_expr(&stmt.expression)?;
            }
            BlockStatement(block) => self.compile_block(block)?,
            VariableDeclaration(decl) => self.compile_var_decl(decl)?,
            FunctionDeclaration(_) => {
                // Já declarada e inicializada no prólogo do corpo/bloco.
            }
            ClassDeclaration(class) => {
                self.compile_class(class)?;
            }
            ReturnStatement(stmt) => {
                match &stmt.argument {
                    Some(argument) => self.compile_expr(argument)?,
                    None => {
                        self.emit_at(Op::LoadUndefined, &[]);
                    }
                }
                self.emit_finallys(0)?;
                self.emit_at(Op::Return, &[]);
            }
            ThrowStatement(stmt) => {
                self.compile_expr(&stmt.argument)?;
                self.emit_at(Op::Throw, &[]);
            }
            IfStatement(stmt) => {
                self.compile_expr(&stmt.test)?;
                let jump_else = self.emit_jump(stmt.test.span(), Op::JumpIfFalse);
                self.compile_stmt(&stmt.consequent)?;
                if let Some(alternate) = &stmt.alternate {
                    let jump_end = self.emit_jump(stmt.test.span(), Op::Jump);
                    self.patch_here(jump_else);
                    self.compile_stmt(alternate)?;
                    self.patch_here(jump_end);
                } else {
                    self.patch_here(jump_else);
                }
            }
            WhileStatement(stmt) => self.compile_while(stmt, None)?,
            DoWhileStatement(stmt) => self.compile_do_while(stmt, None)?,
            ForStatement(stmt) => self.compile_for(stmt, None)?,
            ForInStatement(stmt) => self.compile_for_in(stmt, None)?,
            ForOfStatement(stmt) => self.compile_for_of(stmt, None)?,
            SwitchStatement(stmt) => self.compile_switch(stmt, None)?,
            BreakStatement(stmt) => {
                let label = stmt.label.as_ref().map(|label| label.name.as_str());
                self.emit_break(stmt.span, label)?;
            }
            ContinueStatement(stmt) => {
                let label = stmt.label.as_ref().map(|label| label.name.as_str());
                self.emit_continue(stmt.span, label)?;
            }
            LabeledStatement(stmt) => {
                let label = stmt.label.name.as_str().to_string();
                match &stmt.body {
                    Statement::WhileStatement(inner) => self.compile_while(inner, Some(label))?,
                    Statement::DoWhileStatement(inner) => {
                        self.compile_do_while(inner, Some(label))?
                    }
                    Statement::ForStatement(inner) => self.compile_for(inner, Some(label))?,
                    Statement::ForInStatement(inner) => self.compile_for_in(inner, Some(label))?,
                    Statement::ForOfStatement(inner) => self.compile_for_of(inner, Some(label))?,
                    Statement::SwitchStatement(inner) => self.compile_switch(inner, Some(label))?,
                    other => {
                        self.controls.push(ControlCtx {
                            label: Some(label),
                            break_patches: Vec::new(),
                            continue_patches: Vec::new(),
                            break_depth: self.depth,
                            continue_depth: self.depth,
                            is_loop: false,
                        });
                        self.compile_stmt(other)?;
                        let context = self.controls.pop().expect("contexto de rótulo");
                        let end = self.here();
                        for jump in context.break_patches {
                            self.patch(jump, end);
                        }
                    }
                }
            }
            TryStatement(stmt) => self.compile_try(stmt)?,
            WithStatement(stmt) => {
                self.compile_expr(&stmt.object)?;
                let object = self.store_acc();
                self.emit_at(Op::PushWith, &[u32::from(object)]);
                self.builder.free_reg(object);
                self.depth += 1;
                self.compile_stmt(&stmt.body)?;
                self.emit_at(Op::PopWith, &[]);
                self.depth -= 1;
            }
            ImportDeclaration(decl) => self.compile_import(decl)?,
            ExportNamedDeclaration(decl) => self.compile_export_named(decl)?,
            ExportDefaultDeclaration(decl) => self.compile_export_default(decl)?,
            ExportAllDeclaration(decl) => self.compile_export_all(decl)?,
            TSTypeAliasDeclaration(_) | TSInterfaceDeclaration(_) => {}
            TSEnumDeclaration(_)
            | TSModuleDeclaration(_)
            | TSImportEqualsDeclaration(_)
            | TSExportAssignment(_)
            | TSNamespaceExportDeclaration(_) => {
                return Err(CompileError::new(
                    "sintaxe TypeScript deve ser transpilada antes da compilação",
                ));
            }
        }
        Ok(())
    }

    /// Compila uma declaração `var`/`let`/`const`.
    pub fn compile_var_decl(&mut self, decl: &'b VariableDeclaration<'a>) -> CResult<()> {
        for declarator in &decl.declarations {
            match decl.kind {
                VariableDeclarationKind::Var => {
                    if let Some(init) = &declarator.init {
                        self.compile_expr(init)?;
                        self.bind_pattern(&declarator.id)?;
                    }
                }
                _ => {
                    match &declarator.init {
                        Some(init) => self.compile_expr(init)?,
                        None => {
                            self.emit_at(Op::LoadUndefined, &[]);
                        }
                    }
                    self.bind_pattern(&declarator.id)?;
                }
            }
        }
        Ok(())
    }
}

/// Coleta nomes de `var` em uma lista de instruções, sem entrar em funções.
pub fn collect_var_names(stmts: &[Statement<'_>], out: &mut Vec<String>) {
    for statement in stmts {
        collect_var_names_stmt(statement, out);
    }
}

fn collect_var_names_stmt(statement: &Statement<'_>, out: &mut Vec<String>) {
    use Statement::*;
    match statement {
        VariableDeclaration(decl) if decl.kind == VariableDeclarationKind::Var => {
            for declarator in &decl.declarations {
                crate::context::collect_binding_names(&declarator.id, out);
            }
        }
        BlockStatement(block) => collect_var_names(&block.body, out),
        IfStatement(stmt) => {
            collect_var_names_stmt(&stmt.consequent, out);
            if let Some(alternate) = &stmt.alternate {
                collect_var_names_stmt(alternate, out);
            }
        }
        WhileStatement(stmt) => collect_var_names_stmt(&stmt.body, out),
        DoWhileStatement(stmt) => collect_var_names_stmt(&stmt.body, out),
        ForStatement(stmt) => {
            if let Some(ForStatementInit::VariableDeclaration(decl)) = &stmt.init {
                if decl.kind == VariableDeclarationKind::Var {
                    for declarator in &decl.declarations {
                        crate::context::collect_binding_names(&declarator.id, out);
                    }
                }
            }
            collect_var_names_stmt(&stmt.body, out);
        }
        ForInStatement(stmt) => {
            if let ForStatementLeft::VariableDeclaration(decl) = &stmt.left {
                if decl.kind == VariableDeclarationKind::Var {
                    for declarator in &decl.declarations {
                        crate::context::collect_binding_names(&declarator.id, out);
                    }
                }
            }
            collect_var_names_stmt(&stmt.body, out);
        }
        ForOfStatement(stmt) => {
            if let ForStatementLeft::VariableDeclaration(decl) = &stmt.left {
                if decl.kind == VariableDeclarationKind::Var {
                    for declarator in &decl.declarations {
                        crate::context::collect_binding_names(&declarator.id, out);
                    }
                }
            }
            collect_var_names_stmt(&stmt.body, out);
        }
        SwitchStatement(stmt) => {
            for case in &stmt.cases {
                collect_var_names(&case.consequent, out);
            }
        }
        TryStatement(stmt) => {
            collect_var_names(&stmt.block.body, out);
            if let Some(handler) = &stmt.handler {
                collect_var_names(&handler.body.body, out);
            }
            if let Some(finalizer) = &stmt.finalizer {
                collect_var_names(&finalizer.body, out);
            }
        }
        LabeledStatement(stmt) => collect_var_names_stmt(&stmt.body, out),
        WithStatement(stmt) => collect_var_names_stmt(&stmt.body, out),
        _ => {}
    }
}
