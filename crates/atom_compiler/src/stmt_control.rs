//! Laços, `switch` e `try/catch/finally`.

use atom_bytecode::Op;
use oxc_ast::ast::*;
use oxc_span::GetSpan;

use crate::context::{CResult, CompileError, Compiler, ControlCtx, FinallyEntry, TryCtx};
use crate::pattern::DeclKind;

impl<'b, 'a> Compiler<'b, 'a> {
    pub(crate) fn compile_while(
        &mut self,
        stmt: &'b WhileStatement<'a>,
        label: Option<String>,
    ) -> CResult<()> {
        let depth = self.depth;
        self.controls.push(ControlCtx {
            label,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
            break_depth: depth,
            continue_depth: depth,
            is_loop: true,
        });
        let start = self.here();
        self.compile_expr(&stmt.test)?;
        let jump_end = self.emit_jump(stmt.test.span(), Op::JumpIfFalse);
        self.compile_stmt(&stmt.body)?;
        let context = self.controls.pop().expect("contexto de laço");
        for jump in context.continue_patches {
            self.patch(jump, start);
        }
        let back = self.emit_jump_at(Op::Jump);
        self.patch(back, start);
        let end = self.here();
        self.patch(jump_end, end);
        for jump in context.break_patches {
            self.patch(jump, end);
        }
        Ok(())
    }

    pub(crate) fn compile_do_while(
        &mut self,
        stmt: &'b DoWhileStatement<'a>,
        label: Option<String>,
    ) -> CResult<()> {
        let depth = self.depth;
        self.controls.push(ControlCtx {
            label,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
            break_depth: depth,
            continue_depth: depth,
            is_loop: true,
        });
        let start = self.here();
        self.compile_stmt(&stmt.body)?;
        let continue_target = self.here();
        self.compile_expr(&stmt.test)?;
        let back = self.emit_jump_at(Op::JumpIfTrue);
        self.patch(back, start);
        let context = self.controls.pop().expect("contexto de laço");
        let end = self.here();
        for jump in context.continue_patches {
            self.patch(jump, continue_target);
        }
        for jump in context.break_patches {
            self.patch(jump, end);
        }
        Ok(())
    }

    pub(crate) fn compile_for(
        &mut self,
        stmt: &'b ForStatement<'a>,
        label: Option<String>,
    ) -> CResult<()> {
        let mut pushed_env = false;
        if let Some(init) = &stmt.init {
            match init {
                ForStatementInit::VariableDeclaration(decl) => {
                    if matches!(
                        decl.kind,
                        VariableDeclarationKind::Let | VariableDeclarationKind::Const
                    ) {
                        if self.span_scope_needs_env(stmt.span) {
                            self.emit_scope_push_for_span(stmt.span);
                            self.depth += 1;
                            pushed_env = true;
                        }
                        let kind = if decl.kind == VariableDeclarationKind::Let {
                            DeclKind::Let
                        } else {
                            DeclKind::Const
                        };
                        for declarator in &decl.declarations {
                            self.declare_pattern(&declarator.id, kind)?;
                        }
                    }
                    self.compile_var_decl(decl)?;
                }
                other => {
                    self.compile_for_init_expr(other)?;
                }
            }
        }
        self.controls.push(ControlCtx {
            label,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
            break_depth: self.depth,
            continue_depth: self.depth,
            is_loop: true,
        });
        let test_start = self.here();
        let mut jump_end = None;
        if let Some(test) = &stmt.test {
            self.compile_expr(test)?;
            jump_end = Some(self.emit_jump(test.span(), Op::JumpIfFalse));
        }
        self.compile_stmt(&stmt.body)?;
        let update_start = self.here();
        if let Some(update) = &stmt.update {
            self.compile_expr(update)?;
        }
        let back = self.emit_jump_at(Op::Jump);
        self.patch(back, test_start);
        let context = self.controls.pop().expect("contexto de laço");
        for jump in context.continue_patches {
            self.patch(jump, update_start);
        }
        let end = self.here();
        if let Some(jump) = jump_end {
            self.patch(jump, end);
        }
        for jump in context.break_patches {
            self.patch(jump, end);
        }
        if pushed_env {
            self.emit_at(Op::PopScope, &[]);
            self.depth -= 1;
        }
        Ok(())
    }

    pub(crate) fn compile_for_in(
        &mut self,
        stmt: &'b ForInStatement<'a>,
        label: Option<String>,
    ) -> CResult<()> {
        self.compile_for_iteration(&stmt.left, &stmt.right, &stmt.body, label, true, stmt.span)
    }

    pub(crate) fn compile_for_of(
        &mut self,
        stmt: &'b ForOfStatement<'a>,
        label: Option<String>,
    ) -> CResult<()> {
        self.compile_for_iteration(&stmt.left, &stmt.right, &stmt.body, label, false, stmt.span)
    }

    fn compile_for_iteration(
        &mut self,
        left: &'b ForStatementLeft<'a>,
        right: &'b Expression<'a>,
        body: &'b Statement<'a>,
        label: Option<String>,
        is_in: bool,
        span: oxc_span::Span,
    ) -> CResult<()> {
        let mut pushed_env = false;
        if let ForStatementLeft::VariableDeclaration(decl) = left {
            if matches!(
                decl.kind,
                VariableDeclarationKind::Let | VariableDeclarationKind::Const
            ) {
                if self.span_scope_needs_env(span) {
                    self.emit_scope_push_for_span(span);
                    self.depth += 1;
                    pushed_env = true;
                }
                let kind = if decl.kind == VariableDeclarationKind::Let {
                    DeclKind::Let
                } else {
                    DeclKind::Const
                };
                for declarator in &decl.declarations {
                    self.declare_pattern(&declarator.id, kind)?;
                }
            }
        }
        let continue_depth = self.depth;
        self.controls.push(ControlCtx {
            label,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
            break_depth: continue_depth,
            continue_depth,
            is_loop: true,
        });
        let source = self.eval_to_reg(right)?;
        let iter = self.builder.alloc_reg();
        let value = self.builder.alloc_reg();
        if is_in {
            let keys = self.builder.alloc_reg();
            self.emit_at(Op::NewArray, &[]);
            self.emit_at(Op::StoreReg, &[u32::from(keys)]);
            self.emit_at(Op::ForInKeys, &[u32::from(source), u32::from(keys)]);
            self.emit_at(Op::GetIterator, &[u32::from(keys), u32::from(iter)]);
            self.builder.free_reg(keys);
        } else {
            self.emit_at(Op::GetIterator, &[u32::from(source), u32::from(iter)]);
        }
        self.builder.free_reg(source);
        let start = self.here();
        let done = self.emit_iter_next(iter, value);
        self.bind_for_left(left, value)?;
        self.compile_stmt(body)?;
        // O alvo de continue é o início da próxima iteração.
        let context = self.controls.pop().expect("contexto de laço");
        for jump in context.continue_patches {
            self.patch(jump, start);
        }
        let back = self.emit_jump_at(Op::Jump);
        self.patch(back, start);
        let end = self.here();
        self.patch(done, end);
        for jump in context.break_patches {
            self.patch(jump, end);
        }
        self.emit_at(Op::IteratorClose, &[u32::from(iter)]);
        self.builder.free_reg(value);
        self.builder.free_reg(iter);
        if pushed_env {
            self.emit_at(Op::PopScope, &[]);
            self.depth -= 1;
        }
        Ok(())
    }

    fn bind_for_left(&mut self, left: &'b ForStatementLeft<'a>, value: u16) -> CResult<()> {
        match left {
            ForStatementLeft::VariableDeclaration(decl) => {
                let Some(declarator) = decl.declarations.first() else {
                    return Ok(());
                };
                self.emit_at(Op::LoadReg, &[u32::from(value)]);
                self.bind_pattern(&declarator.id)?;
            }
            ForStatementLeft::AssignmentTargetIdentifier(id) => {
                self.emit_at(Op::LoadReg, &[u32::from(value)]);
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_assign_binding(loc, id.name.as_str());
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::StoreName, &[index]);
                }
            }
            ForStatementLeft::StaticMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::LoadReg, &[u32::from(value)]);
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            ForStatementLeft::ComputedMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.eval_to_reg(&member.expression)?;
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::LoadReg, &[u32::from(value)]);
                self.emit_at(Op::SetElem, &[u32::from(obj), u32::from(key), fb]);
                self.builder.free_reg(key);
                self.builder.free_reg(obj);
            }
            ForStatementLeft::PrivateFieldExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let mangled = format!("\u{0}#{}", member.field.name.as_str());
                let key = self.name(&mangled);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::LoadReg, &[u32::from(value)]);
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            _ => {
                return Err(CompileError::new(
                    "alvo de for-in/for-of não suportado (use identificador ou membro)",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn compile_switch(
        &mut self,
        stmt: &'b SwitchStatement<'a>,
        label: Option<String>,
    ) -> CResult<()> {
        let discriminant = self.eval_to_reg(&stmt.discriminant)?;
        let outer_depth = self.depth;
        let needs_env = self.span_scope_needs_env(stmt.span);
        if needs_env {
            self.emit_scope_push_for_span(stmt.span);
            self.depth += 1;
        }
        for case in &stmt.cases {
            self.predeclare_lexical(&case.consequent)?;
            self.hoist_functions(&case.consequent)?;
        }
        self.controls.push(ControlCtx {
            label,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
            break_depth: outer_depth,
            continue_depth: outer_depth,
            is_loop: false,
        });
        let mut case_jumps: Vec<Option<usize>> = Vec::new();
        let mut default_jump: Option<usize> = None;
        for case in &stmt.cases {
            if let Some(test) = &case.test {
                self.compile_expr(test)?;
                self.emit_at(Op::StrictEq, &[u32::from(discriminant)]);
                let jump = self.emit_jump_at(Op::JumpIfTrue);
                case_jumps.push(Some(jump));
            } else {
                case_jumps.push(None);
            }
        }
        let dispatch_end = self.emit_jump_at(Op::Jump);
        for (index, case) in stmt.cases.iter().enumerate() {
            let case_start = self.here();
            if let Some(jump) = case_jumps[index] {
                self.patch(jump, case_start);
            }
            if case.test.is_none() {
                default_jump = Some(case_start);
            }
            for statement in &case.consequent {
                self.compile_stmt(statement)?;
            }
        }
        let fallthrough_end = self.here();
        self.patch(dispatch_end, default_jump.unwrap_or(fallthrough_end));
        if needs_env {
            self.emit_at(Op::PopScope, &[]);
        }
        let end = self.here();
        let context = self.controls.pop().expect("contexto de switch");
        for jump in context.break_patches {
            self.patch(jump, end);
        }
        self.builder.free_reg(discriminant);
        if needs_env {
            self.depth -= 1;
        }
        Ok(())
    }

    pub(crate) fn compile_try(&mut self, stmt: &'b TryStatement<'a>) -> CResult<()> {
        let depth_at_try = self.depth;
        let has_finally = stmt.finalizer.is_some();
        let (entry_b, id_b) = self.open_exception();
        if let Some(finalizer) = &stmt.finalizer {
            self.finally_stack.push(FinallyEntry {
                block: finalizer,
                try_id: id_b,
                env_depth: depth_at_try,
            });
        }
        self.try_stack.push(TryCtx { id: id_b });
        self.compile_block(&stmt.block)?;
        self.try_stack.pop();
        self.close_exception(entry_b);
        let jump_normal = self.emit_jump_at(Op::Jump);
        let mut jump_after_catch: Option<usize> = None;
        let mut entry_c: Option<usize> = None;
        if let Some(handler) = &stmt.handler {
            let catch_pc = self.here();
            self.set_handler(entry_b, catch_pc);
            let catch_try = if has_finally {
                let (entry_c_idx, id_c) = self.open_exception();
                entry_c = Some(entry_c_idx);
                Some(id_c)
            } else {
                None
            };
            if let Some(id_c) = catch_try {
                self.try_stack.push(TryCtx { id: id_c });
            }
            self.depth = depth_at_try;
            self.compile_catch(handler)?;
            if catch_try.is_some() {
                self.try_stack.pop();
            }
            if let Some(entry_c_idx) = entry_c {
                self.close_exception(entry_c_idx);
            }
            jump_after_catch = Some(self.emit_jump_at(Op::Jump));
        }
        if has_finally {
            self.finally_stack.pop();
            let finally_exc_pc = self.here();
            if let Some(entry_c) = entry_c {
                self.set_handler(entry_c, finally_exc_pc);
            } else {
                self.set_handler(entry_b, finally_exc_pc);
            }
            let finalizer = stmt.finalizer.as_ref().expect("finalizador");
            self.depth = depth_at_try;
            let exc_reg = self.builder.alloc_reg();
            self.emit_at(Op::StoreReg, &[u32::from(exc_reg)]);
            self.compile_block(finalizer)?;
            self.emit_at(Op::LoadReg, &[u32::from(exc_reg)]);
            self.emit_at(Op::Throw, &[]);
            self.builder.free_reg(exc_reg);
        }
        let normal = self.here();
        self.patch(jump_normal, normal);
        if let Some(jump) = jump_after_catch {
            self.patch(jump, normal);
        }
        if let Some(finalizer) = &stmt.finalizer {
            self.depth = depth_at_try;
            self.compile_block(finalizer)?;
        }
        Ok(())
    }

    fn compile_catch(&mut self, handler: &'b CatchClause<'a>) -> CResult<()> {
        let needs_env = match &handler.param {
            Some(param) => self.catch_param_needs_env(Some(&param.pattern)),
            None => false,
        };
        if needs_env {
            self.emit_scope_push_for_span(handler.span);
            self.depth += 1;
        }
        if let Some(param) = &handler.param {
            self.declare_pattern(&param.pattern, DeclKind::Let)?;
            self.bind_pattern(&param.pattern)?;
        }
        self.compile_block(&handler.body)?;
        if needs_env {
            self.emit_at(Op::PopScope, &[]);
            self.depth -= 1;
        }
        Ok(())
    }
}
