//! Operadores, atribuições, atualizações e `yield`.

use atom_bytecode::Op;
use oxc_ast::ast::*;

use crate::context::{CResult, CompileError, Compiler};
use crate::scope_info::BindingLoc;

/// Local de destino de uma atribuição lógica.
enum LogicalPlace {
    Name(u32),
    /// Ligação local, índice da mensagem de `const` (se houver) e índice do
    /// nome para `StoreSlot`.
    Local(BindingLoc, Option<u32>, u32),
    Static(u16, u32),
    Computed(u16, u16),
}

impl<'b, 'a> Compiler<'b, 'a> {
    pub(crate) fn compile_unary(&mut self, unary: &'b UnaryExpression<'a>) -> CResult<()> {
        use UnaryOperator::*;
        match unary.operator {
            Typeof => {
                if let Expression::Identifier(id) = &unary.argument {
                    if self.emit_load_local_ref(id.span, id.name.as_str()) {
                        self.emit_at(Op::Typeof, &[]);
                    } else {
                        let index = self.name(id.name.as_str());
                        self.emit_at(Op::TypeofName, &[index]);
                    }
                    return Ok(());
                }
                self.compile_expr(&unary.argument)?;
                self.emit_at(Op::Typeof, &[]);
            }
            Delete => match &unary.argument {
                Expression::StaticMemberExpression(member) => {
                    let obj = self.eval_to_reg(&member.object)?;
                    let key = self.name(member.property.name.as_str());
                    self.emit_at(Op::DeleteProp, &[u32::from(obj), key]);
                    self.builder.free_reg(obj);
                }
                Expression::ComputedMemberExpression(member) => {
                    let obj = self.eval_to_reg(&member.object)?;
                    let key = self.eval_to_reg(&member.expression)?;
                    self.emit_at(Op::DeleteElem, &[u32::from(obj), u32::from(key)]);
                    self.builder.free_reg(key);
                    self.builder.free_reg(obj);
                }
                Expression::PrivateFieldExpression(member) => {
                    let obj = self.eval_to_reg(&member.object)?;
                    let mangled = format!("\u{0}#{}", member.field.name.as_str());
                    let key = self.name(&mangled);
                    self.emit_at(Op::DeleteProp, &[u32::from(obj), key]);
                    self.builder.free_reg(obj);
                }
                Expression::Identifier(id) => {
                    if self.binding_ref_loc(id.span).is_some() {
                        self.emit_at(Op::LoadFalse, &[]);
                    } else {
                        let key = self.name(id.name.as_str());
                        self.emit_at(Op::DeleteName, &[key]);
                    }
                }
                other => {
                    self.compile_expr(other)?;
                    self.emit_at(Op::LoadTrue, &[]);
                }
            },
            Void => {
                self.compile_expr(&unary.argument)?;
                self.emit_at(Op::LoadUndefined, &[]);
            }
            _ => {
                self.compile_expr(&unary.argument)?;
                let op = match unary.operator {
                    UnaryPlus => Op::Pos,
                    UnaryNegation => Op::Neg,
                    LogicalNot => Op::Not,
                    BitwiseNot => Op::BitNot,
                    Typeof | Void | Delete => unreachable!("tratados acima"),
                };
                self.emit_at(op, &[]);
            }
        }
        Ok(())
    }

    pub(crate) fn compile_binary(&mut self, binary: &'b BinaryExpression<'a>) -> CResult<()> {
        let left = self.eval_to_reg(&binary.left)?;
        self.compile_expr(&binary.right)?;
        let op = binary_op(binary.operator);
        self.emit_at(op, &[u32::from(left)]);
        self.builder.free_reg(left);
        Ok(())
    }

    pub(crate) fn compile_logical(&mut self, logical: &'b LogicalExpression<'a>) -> CResult<()> {
        self.compile_expr(&logical.left)?;
        let jump = match logical.operator {
            LogicalOperator::And => self.emit_jump(span_of_expr(&logical.left), Op::JumpIfFalse),
            LogicalOperator::Or => self.emit_jump(span_of_expr(&logical.left), Op::JumpIfTrue),
            LogicalOperator::Coalesce => {
                let jump_eval = self.emit_jump_at(Op::JumpIfNullish);
                let jump_end = self.emit_jump_at(Op::Jump);
                self.patch_here(jump_eval);
                self.compile_expr(&logical.right)?;
                self.patch_here(jump_end);
                return Ok(());
            }
        };
        self.compile_expr(&logical.right)?;
        self.patch_here(jump);
        Ok(())
    }

    pub(crate) fn compile_assignment(
        &mut self,
        assign: &'b AssignmentExpression<'a>,
    ) -> CResult<()> {
        use AssignmentOperator::*;
        match assign.operator {
            Assign => {
                self.compile_assign_target_value(&assign.left, &assign.right)?;
            }
            LogicalOr | LogicalAnd | LogicalNullish => {
                self.compile_logical_assignment(&assign.left, &assign.right, assign.operator)?;
            }
            compound => {
                let op = compound_binary_op(compound)?;
                self.compile_compound_assignment(&assign.left, &assign.right, op)?;
            }
        }
        Ok(())
    }

    fn compile_assign_target_value(
        &mut self,
        target: &'b AssignmentTarget<'a>,
        right: &'b Expression<'a>,
    ) -> CResult<()> {
        use AssignmentTarget::*;
        match target {
            AssignmentTargetIdentifier(id) => {
                self.compile_expr(right)?;
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_assign_binding(loc, id.name.as_str());
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::StoreName, &[index]);
                }
            }
            StaticMemberExpression(member) => {
                if matches!(member.object, Expression::Super(_)) {
                    self.compile_expr(right)?;
                    let key = self.name(member.property.name.as_str());
                    let fb = u32::from(self.builder.alloc_feedback());
                    self.emit_at(Op::SetSuperProp, &[key, fb]);
                    return Ok(());
                }
                let obj = self.eval_to_reg(&member.object)?;
                self.compile_expr(right)?;
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            ComputedMemberExpression(member) => {
                if matches!(member.object, Expression::Super(_)) {
                    let key = self.eval_to_reg(&member.expression)?;
                    self.compile_expr(right)?;
                    let fb = u32::from(self.builder.alloc_feedback());
                    self.emit_at(Op::SetSuperElem, &[u32::from(key), fb]);
                    self.builder.free_reg(key);
                    return Ok(());
                }
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.eval_to_reg(&member.expression)?;
                self.compile_expr(right)?;
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::SetElem, &[u32::from(obj), u32::from(key), fb]);
                self.builder.free_reg(key);
                self.builder.free_reg(obj);
            }
            PrivateFieldExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                self.compile_expr(right)?;
                let mangled = format!("\u{0}#{}", member.field.name.as_str());
                let key = self.name(&mangled);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            _ => {
                self.compile_expr(right)?;
                self.assign_target(target)?;
            }
        }
        Ok(())
    }

    fn compile_compound_assignment(
        &mut self,
        target: &'b AssignmentTarget<'a>,
        right: &'b Expression<'a>,
        op: Op,
    ) -> CResult<()> {
        use AssignmentTarget::*;
        match target {
            AssignmentTargetIdentifier(id) => {
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_load_binding_ref(id.span, id.name.as_str());
                    let left = self.store_acc();
                    self.compile_expr(right)?;
                    self.emit_at(op, &[u32::from(left)]);
                    self.builder.free_reg(left);
                    self.emit_assign_binding(loc, id.name.as_str());
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::LoadName, &[index]);
                    let left = self.store_acc();
                    self.compile_expr(right)?;
                    self.emit_at(op, &[u32::from(left)]);
                    self.builder.free_reg(left);
                    self.emit_at(Op::StoreName, &[index]);
                }
            }
            StaticMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                let left = self.store_acc();
                self.compile_expr(right)?;
                self.emit_at(op, &[u32::from(left)]);
                self.builder.free_reg(left);
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            ComputedMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.eval_to_reg(&member.expression)?;
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key), fb]);
                let left = self.store_acc();
                self.compile_expr(right)?;
                self.emit_at(op, &[u32::from(left)]);
                self.builder.free_reg(left);
                self.emit_at(Op::SetElem, &[u32::from(obj), u32::from(key), fb]);
                self.builder.free_reg(key);
                self.builder.free_reg(obj);
            }
            PrivateFieldExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let mangled = format!("\u{0}#{}", member.field.name.as_str());
                let key = self.name(&mangled);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                let left = self.store_acc();
                self.compile_expr(right)?;
                self.emit_at(op, &[u32::from(left)]);
                self.builder.free_reg(left);
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            _ => {
                return Err(CompileError::new(
                    "atribuição composta em destructuring não suportada",
                ));
            }
        }
        Ok(())
    }

    fn compile_logical_assignment(
        &mut self,
        target: &'b AssignmentTarget<'a>,
        right: &'b Expression<'a>,
        operator: AssignmentOperator,
    ) -> CResult<()> {
        use AssignmentTarget::*;
        let place = match target {
            AssignmentTargetIdentifier(id) => {
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_load_binding_ref(id.span, id.name.as_str());
                    let message = if loc.is_mutable() {
                        None
                    } else {
                        Some(self.builder.string_constant(&format!(
                            "Assignment to constant variable '{}'.",
                            id.name.as_str()
                        )))
                    };
                    let name_index = self.name(id.name.as_str());
                    LogicalPlace::Local(loc, message, name_index)
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::LoadName, &[index]);
                    LogicalPlace::Name(index)
                }
            }
            StaticMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                LogicalPlace::Static(obj, key)
            }
            ComputedMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key_reg = self.eval_to_reg(&member.expression)?;
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key_reg), fb]);
                LogicalPlace::Computed(obj, key_reg)
            }
            _ => {
                return Err(CompileError::new(
                    "atribuição lógica só é suportada em identificador ou membro",
                ));
            }
        };
        let skip = match operator {
            AssignmentOperator::LogicalAnd => self.emit_jump_at(Op::JumpIfFalse),
            AssignmentOperator::LogicalOr => self.emit_jump_at(Op::JumpIfTrue),
            _ => {
                let eval = self.emit_jump_at(Op::JumpIfNullish);
                let skip = self.emit_jump_at(Op::Jump);
                self.patch_here(eval);
                self.compile_expr(right)?;
                self.store_to_place(place);
                self.patch_here(skip);
                return Ok(());
            }
        };
        self.compile_expr(right)?;
        self.store_to_place(place);
        self.patch_here(skip);
        Ok(())
    }

    fn store_to_place(&mut self, place: LogicalPlace) {
        match place {
            LogicalPlace::Name(index) => {
                self.emit_at(Op::StoreName, &[index]);
            }
            LogicalPlace::Local(loc, message, name_index) => {
                if let Some(index) = message {
                    self.emit_at(Op::ThrowTypeError, &[index]);
                } else {
                    match loc {
                        BindingLoc::Reg(local) => {
                            self.emit_at(Op::StoreReg, &[u32::from(local.reg)]);
                        }
                        BindingLoc::Slot(slot) => {
                            self.emit_at(
                                Op::StoreSlot,
                                &[
                                    u32::from(slot.key),
                                    u32::from(slot.slot),
                                    name_index,
                                ],
                            );
                        }
                    }
                }
            }
            LogicalPlace::Static(obj, key) => {
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                self.builder.free_reg(obj);
            }
            LogicalPlace::Computed(obj, key_reg) => {
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::SetElem, &[u32::from(obj), u32::from(key_reg), fb]);
                self.builder.free_reg(key_reg);
                self.builder.free_reg(obj);
            }
        }
    }

    pub(crate) fn compile_update(&mut self, update: &'b UpdateExpression<'a>) -> CResult<()> {
        let delta = match update.operator {
            UpdateOperator::Increment => Op::Inc,
            UpdateOperator::Decrement => Op::Dec,
        };
        use SimpleAssignmentTarget::*;
        match &update.argument {
            AssignmentTargetIdentifier(id) => {
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_load_binding_ref(id.span, id.name.as_str());
                    self.emit_at(Op::ToNumber, &[]);
                    if update.prefix {
                        self.emit_at(delta, &[]);
                        self.emit_assign_binding(loc, id.name.as_str());
                    } else {
                        let old = self.store_acc();
                        self.emit_at(delta, &[]);
                        self.emit_assign_binding(loc, id.name.as_str());
                        if loc.is_mutable() {
                            self.emit_at(Op::LoadReg, &[u32::from(old)]);
                        }
                        self.builder.free_reg(old);
                    }
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::LoadName, &[index]);
                    self.emit_at(Op::ToNumber, &[]);
                    if update.prefix {
                        self.emit_at(delta, &[]);
                        self.emit_at(Op::StoreName, &[index]);
                    } else {
                        let old = self.store_acc();
                        self.emit_at(delta, &[]);
                        self.emit_at(Op::StoreName, &[index]);
                        self.emit_at(Op::LoadReg, &[u32::from(old)]);
                        self.builder.free_reg(old);
                    }
                }
            }
            StaticMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                self.emit_at(Op::ToNumber, &[]);
                let old = self.store_acc();
                self.emit_at(delta, &[]);
                self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
                if !update.prefix {
                    self.emit_at(Op::LoadReg, &[u32::from(old)]);
                }
                self.builder.free_reg(old);
                self.builder.free_reg(obj);
            }
            ComputedMemberExpression(member) => {
                let obj = self.eval_to_reg(&member.object)?;
                let key_reg = self.eval_to_reg(&member.expression)?;
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key_reg), fb]);
                self.emit_at(Op::ToNumber, &[]);
                let old = self.store_acc();
                self.emit_at(delta, &[]);
                self.emit_at(Op::SetElem, &[u32::from(obj), u32::from(key_reg), fb]);
                if !update.prefix {
                    self.emit_at(Op::LoadReg, &[u32::from(old)]);
                }
                self.builder.free_reg(old);
                self.builder.free_reg(key_reg);
                self.builder.free_reg(obj);
            }
            _ => {
                return Err(CompileError::new(
                    "operador de atualização só suporta identificador ou membro",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn compile_yield(&mut self, yield_expr: &'b YieldExpression<'a>) -> CResult<()> {
        if !self.in_generator {
            return Err(CompileError::new("yield fora de função geradora"));
        }
        if yield_expr.delegate {
            let src = match &yield_expr.argument {
                Some(arg) => self.eval_to_reg(arg)?,
                None => {
                    return Err(CompileError::new("yield* exige expressão"));
                }
            };
            let iter = self.builder.alloc_reg();
            let val = self.builder.alloc_reg();
            self.emit_at(Op::GetIterator, &[u32::from(src), u32::from(iter)]);
            let loop_start = self.here();
            let done = self.emit_iter_next(iter, val);
            self.emit_at(Op::LoadReg, &[u32::from(val)]);
            self.emit_at(Op::Yield, &[]);
            let back = self.emit_jump_current(Op::Jump);
            self.patch(back, loop_start);
            self.patch_here(done);
            self.emit_at(Op::LoadReg, &[u32::from(val)]);
            self.builder.free_reg(val);
            self.builder.free_reg(iter);
            self.builder.free_reg(src);
            return Ok(());
        }
        match &yield_expr.argument {
            Some(arg) => self.compile_expr(arg)?,
            None => {
                self.emit_at(Op::LoadUndefined, &[]);
            }
        }
        self.emit_at(Op::Yield, &[]);
        Ok(())
    }

    /// Emite um salto para o destino atual, devolvendo o offset a corrigir.
    pub fn emit_jump_current(&mut self, op: Op) -> usize {
        let jump = self.builder.emit_jump(op);
        let target = self.here();
        self.patch(jump, target);
        jump
    }
}

pub(crate) fn span_of_expr(expr: &Expression<'_>) -> oxc_span::Span {
    oxc_span::GetSpan::span(expr)
}

fn binary_op(operator: BinaryOperator) -> Op {
    use BinaryOperator::*;
    match operator {
        Equality => Op::Eq,
        Inequality => Op::Ne,
        StrictEquality => Op::StrictEq,
        StrictInequality => Op::StrictNe,
        LessThan => Op::Lt,
        LessEqualThan => Op::Le,
        GreaterThan => Op::Gt,
        GreaterEqualThan => Op::Ge,
        Addition => Op::Add,
        Subtraction => Op::Sub,
        Multiplication => Op::Mul,
        Division => Op::Div,
        Remainder => Op::Mod,
        Exponential => Op::Pow,
        ShiftLeft => Op::Shl,
        ShiftRight => Op::Shr,
        ShiftRightZeroFill => Op::Ushr,
        BitwiseOR => Op::BitOr,
        BitwiseXOR => Op::BitXor,
        BitwiseAnd => Op::BitAnd,
        In => Op::In,
        Instanceof => Op::Instanceof,
    }
}

fn compound_binary_op(operator: AssignmentOperator) -> CResult<Op> {
    use AssignmentOperator::*;
    Ok(match operator {
        Addition => Op::Add,
        Subtraction => Op::Sub,
        Multiplication => Op::Mul,
        Division => Op::Div,
        Remainder => Op::Mod,
        Exponential => Op::Pow,
        ShiftLeft => Op::Shl,
        ShiftRight => Op::Shr,
        ShiftRightZeroFill => Op::Ushr,
        BitwiseOR => Op::BitOr,
        BitwiseXOR => Op::BitXor,
        BitwiseAnd => Op::BitAnd,
        _ => return Err(CompileError::new("operador de atribuição inválido")),
    })
}
