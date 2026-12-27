//! Padrões de ligação (declarações/parâmetros) e de atribuição (destructuring).

use atom_bytecode::Op;
use oxc_ast::ast::*;

use crate::context::{CResult, CompileError, Compiler};
use crate::scope_info::BindingLoc;

/// Tipo de ligação declarada em padrões.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeclKind {
    Let,
    Const,
}

impl DeclKind {
    fn op(self) -> Op {
        match self {
            Self::Let => Op::DeclareLet,
            Self::Const => Op::DeclareConst,
        }
    }
}

impl<'b, 'a> Compiler<'b, 'a> {
    /// Declara todos os identificadores de um padrão no ambiente atual.
    pub fn declare_pattern(
        &mut self,
        pattern: &'b BindingPattern<'a>,
        kind: DeclKind,
    ) -> CResult<()> {
        let mut idents = Vec::new();
        crate::context::collect_binding_idents(pattern, &mut idents);
        for (name, span) in idents {
            match self.binding_decl_loc(span) {
                Some(BindingLoc::Reg(local)) => {
                    // TDZ inicializado no começo da unidade; só o escopo raiz
                    // mantém a declaração no ambiente (compatibilidade).
                    if local.root_scope {
                        let index = self.name(&name);
                        self.emit_at(kind.op(), &[index]);
                    }
                    continue;
                }
                Some(BindingLoc::Slot(_)) => continue,
                None => {
                    let index = self.name(&name);
                    self.emit_at(kind.op(), &[index]);
                }
            }
        }
        Ok(())
    }

    /// Liga o valor no acumulador ao padrão (registrador/slot locais, `InitName` no ambiente).
    pub fn bind_pattern(&mut self, pattern: &'b BindingPattern<'a>) -> CResult<()> {
        use BindingPatternKind::*;
        match &pattern.kind {
            BindingIdentifier(id) => {
                if let Some(loc) = self.binding_decl_loc(id.span) {
                    self.emit_init_binding(loc);
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::InitName, &[index]);
                }
            }
            AssignmentPattern(assign) => {
                let reg = self.builder.alloc_reg();
                self.emit_at(Op::StoreReg, &[u32::from(reg)]);
                self.emit_at(Op::LoadReg, &[u32::from(reg)]);
                let skip = self.emit_jump_at(Op::JumpIfNotUndefined);
                self.compile_expr(&assign.right)?;
                self.patch_here(skip);
                self.builder.free_reg(reg);
                self.bind_pattern(&assign.left)?;
            }
            ObjectPattern(object) => self.bind_object_pattern(object)?,
            ArrayPattern(array) => self.bind_array_pattern(array)?,
        }
        Ok(())
    }

    fn bind_object_pattern(&mut self, pattern: &'b ObjectPattern<'a>) -> CResult<()> {
        let obj = self.builder.alloc_reg();
        self.emit_at(Op::StoreReg, &[u32::from(obj)]);
        let mut used_keys: Vec<u32> = Vec::new();
        for property in &pattern.properties {
            if property.computed {
                let key = self.builder.alloc_reg();
                self.compile_expr_in_property_key(&property.key)?;
                self.emit_at(Op::StoreReg, &[u32::from(key)]);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key), fb]);
                self.builder.free_reg(key);
            } else {
                let key = self.key_index(&property.key)?;
                used_keys.push(key);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
            }
            self.bind_pattern(&property.value)?;
        }
        if let Some(rest) = &pattern.rest {
            let keys = self.builder.alloc_reg();
            self.emit_at(Op::NewArray, &[]);
            self.emit_at(Op::StoreReg, &[u32::from(keys)]);
            for key in used_keys {
                self.emit_at(Op::LoadConst, &[key]);
                self.emit_at(Op::ArrayAppend, &[u32::from(keys)]);
            }
            self.emit_at(Op::ObjectRest, &[u32::from(obj), u32::from(keys)]);
            self.builder.free_reg(keys);
            self.bind_pattern(&rest.argument)?;
        }
        self.builder.free_reg(obj);
        Ok(())
    }

    fn bind_array_pattern(&mut self, pattern: &'b ArrayPattern<'a>) -> CResult<()> {
        let iter = self.builder.alloc_reg();
        let value = self.builder.alloc_reg();
        self.emit_at(Op::StoreReg, &[u32::from(value)]);
        self.emit_at(Op::GetIterator, &[u32::from(value), u32::from(iter)]);
        let elem = self.builder.alloc_reg();
        for element in &pattern.elements {
            let done = self.emit_iter_next(iter, elem);
            let have = self.emit_jump_at(Op::Jump);
            self.patch_here(done);
            self.emit_at(Op::LoadUndefined, &[]);
            self.emit_at(Op::StoreReg, &[u32::from(elem)]);
            self.patch_here(have);
            if let Some(element) = element {
                self.emit_at(Op::LoadReg, &[u32::from(elem)]);
                self.bind_pattern(element)?;
            }
        }
        if let Some(rest) = &pattern.rest {
            self.emit_at(Op::IteratorRest, &[u32::from(iter), u32::from(elem)]);
            self.emit_at(Op::LoadReg, &[u32::from(elem)]);
            self.bind_pattern(&rest.argument)?;
        }
        self.builder.free_reg(elem);
        self.builder.free_reg(iter);
        self.builder.free_reg(value);
        Ok(())
    }

    /// Avalia uma chave computada de propriedade em padrão de objeto.
    fn compile_expr_in_property_key(&mut self, key: &'b PropertyKey<'a>) -> CResult<()> {
        use PropertyKey::*;
        match key {
            StaticIdentifier(name) => {
                let index = self.name(name.name.as_str());
                self.emit_at(Op::LoadConst, &[index]);
                Ok(())
            }
            StringLiteral(literal) => {
                let text = literal.value.as_str();
                let index = self.builder.string_constant(text);
                self.emit_at(Op::LoadConst, &[index]);
                Ok(())
            }
            NumericLiteral(literal) => {
                let index = self.builder.number_constant(literal.value);
                self.emit_at(Op::LoadConst, &[index]);
                Ok(())
            }
            _ => Err(CompileError::new("chave computada não suportada em padrão")),
        }
    }

    /// Atribui o valor no acumulador a um alvo de atribuição.
    pub fn assign_target(&mut self, target: &'b AssignmentTarget<'a>) -> CResult<()> {
        use AssignmentTarget::*;
        match target {
            AssignmentTargetIdentifier(id) => {
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_assign_binding(loc, id.name.as_str());
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::StoreName, &[index]);
                }
            }
            TSAsExpression(_)
            | TSSatisfiesExpression(_)
            | TSNonNullExpression(_)
            | TSTypeAssertion(_) => {
                return Err(CompileError::new(
                    "alvo de atribuição TypeScript deve ser transpilado antes",
                ));
            }
            StaticMemberExpression(member) => self.assign_static_member(member)?,
            ComputedMemberExpression(member) => self.assign_computed_member(member)?,
            PrivateFieldExpression(member) => self.assign_private_member(member)?,
            ArrayAssignmentTarget(array) => self.assign_array_target(array)?,
            ObjectAssignmentTarget(object) => self.assign_object_target(object)?,
        }
        Ok(())
    }

    /// Atribui o valor no acumulador a uma propriedade estática de um alvo.
    fn assign_static_member(&mut self, member: &'b StaticMemberExpression<'a>) -> CResult<()> {
        let value_reg = self.store_acc();
        let obj = self.eval_to_reg(&member.object)?;
        let key = self.name(member.property.name.as_str());
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::LoadReg, &[u32::from(value_reg)]);
        self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
        self.builder.free_reg(obj);
        self.builder.free_reg(value_reg);
        Ok(())
    }

    fn assign_computed_member(&mut self, member: &'b ComputedMemberExpression<'a>) -> CResult<()> {
        let value_reg = self.store_acc();
        let obj = self.eval_to_reg(&member.object)?;
        let key_reg = self.eval_to_reg(&member.expression)?;
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::LoadReg, &[u32::from(value_reg)]);
        self.emit_at(Op::SetElem, &[u32::from(obj), u32::from(key_reg), fb]);
        self.builder.free_reg(key_reg);
        self.builder.free_reg(obj);
        self.builder.free_reg(value_reg);
        Ok(())
    }

    fn assign_private_member(&mut self, member: &'b PrivateFieldExpression<'a>) -> CResult<()> {
        let value_reg = self.store_acc();
        let obj = self.eval_to_reg(&member.object)?;
        let mangled = format!("\u{0}#{}", member.field.name.as_str());
        let key = self.name(&mangled);
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::LoadReg, &[u32::from(value_reg)]);
        self.emit_at(Op::SetProp, &[u32::from(obj), key, fb]);
        self.builder.free_reg(obj);
        self.builder.free_reg(value_reg);
        Ok(())
    }

    fn assign_array_target(&mut self, target: &'b ArrayAssignmentTarget<'a>) -> CResult<()> {
        let iter = self.builder.alloc_reg();
        let value = self.store_acc();
        self.emit_at(Op::GetIterator, &[u32::from(value), u32::from(iter)]);
        let elem = self.builder.alloc_reg();
        for element in &target.elements {
            let done = self.emit_iter_next(iter, elem);
            self.patch_here(done);
            if let Some(element) = element {
                self.emit_at(Op::LoadReg, &[u32::from(elem)]);
                self.assign_maybe_default(element)?;
            }
        }
        if let Some(rest) = &target.rest {
            self.emit_at(Op::IteratorRest, &[u32::from(iter), u32::from(elem)]);
            self.emit_at(Op::LoadReg, &[u32::from(elem)]);
            self.assign_target(&rest.target)?;
        }
        self.builder.free_reg(elem);
        self.builder.free_reg(iter);
        self.builder.free_reg(value);
        Ok(())
    }

    fn assign_object_target(&mut self, target: &'b ObjectAssignmentTarget<'a>) -> CResult<()> {
        let obj = self.store_acc();
        let mut used_keys: Vec<u32> = Vec::new();
        for property in &target.properties {
            match property {
                AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(ident) => {
                    let name = ident.binding.name.as_str().to_string();
                    let key = self.name(&name);
                    used_keys.push(key);
                    let fb = u32::from(self.builder.alloc_feedback());
                    self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                    if let Some(init) = &ident.init {
                        let reg = self.store_acc();
                        let skip = self.emit_jump_at(Op::JumpIfNotUndefined);
                        self.compile_expr(init)?;
                        self.patch_here(skip);
                        self.emit_at(Op::StoreReg, &[u32::from(reg)]);
                        self.emit_at(Op::LoadReg, &[u32::from(reg)]);
                        self.builder.free_reg(reg);
                    }
                    if let Some(loc) = self.binding_ref_loc(ident.binding.span) {
                        self.emit_assign_binding(loc, &name);
                    } else {
                        let index = self.name(&name);
                        self.emit_at(Op::StoreName, &[index]);
                    }
                }
                AssignmentTargetProperty::AssignmentTargetPropertyProperty(prop) => {
                    let computed = prop.computed;
                    if computed {
                        let key_reg = self.eval_to_reg_from_key(&prop.name)?;
                        let fb = u32::from(self.builder.alloc_feedback());
                        self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key_reg), fb]);
                        self.builder.free_reg(key_reg);
                    } else {
                        let key = self.key_index(&prop.name)?;
                        used_keys.push(key);
                        let fb = u32::from(self.builder.alloc_feedback());
                        self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                    }
                    self.assign_maybe_default(&prop.binding)?;
                }
            }
        }
        if let Some(rest) = &target.rest {
            let keys = self.builder.alloc_reg();
            self.emit_at(Op::NewArray, &[]);
            self.emit_at(Op::StoreReg, &[u32::from(keys)]);
            for key in used_keys {
                self.emit_at(Op::LoadConst, &[key]);
                self.emit_at(Op::ArrayAppend, &[u32::from(keys)]);
            }
            self.emit_at(Op::ObjectRest, &[u32::from(obj), u32::from(keys)]);
            self.builder.free_reg(keys);
            self.assign_target(&rest.target)?;
        }
        self.builder.free_reg(obj);
        Ok(())
    }

    fn eval_to_reg_from_key(&mut self, key: &'b PropertyKey<'a>) -> CResult<u16> {
        self.compile_expr_in_property_key(key)?;
        Ok(self.store_acc())
    }

    /// Avalia uma expressão e guarda o resultado em um registrador temporário.
    pub fn eval_to_reg(&mut self, expr: &'b Expression<'a>) -> CResult<u16> {
        self.compile_expr(expr)?;
        Ok(self.store_acc())
    }

    /// Move o acumulador para um registrador temporário.
    pub fn store_acc(&mut self) -> u16 {
        let reg = self.builder.alloc_reg();
        self.emit_at(Op::StoreReg, &[u32::from(reg)]);
        reg
    }

    /// Atribui um `AssignmentTargetMaybeDefault` (com default opcional).
    pub fn assign_maybe_default(
        &mut self,
        target: &'b AssignmentTargetMaybeDefault<'a>,
    ) -> CResult<()> {
        use AssignmentTargetMaybeDefault::*;
        match target {
            AssignmentTargetWithDefault(with_default) => {
                let reg = self.store_acc();
                let skip = self.emit_jump_at(Op::JumpIfNotUndefined);
                self.compile_expr(&with_default.init)?;
                self.emit_at(Op::StoreReg, &[u32::from(reg)]);
                self.patch_here(skip);
                self.emit_at(Op::LoadReg, &[u32::from(reg)]);
                self.builder.free_reg(reg);
                self.assign_target(&with_default.binding)?;
            }
            AssignmentTargetIdentifier(id) => {
                if let Some(loc) = self.binding_ref_loc(id.span) {
                    self.emit_assign_binding(loc, id.name.as_str());
                } else {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::StoreName, &[index]);
                }
            }
            TSAsExpression(_)
            | TSSatisfiesExpression(_)
            | TSNonNullExpression(_)
            | TSTypeAssertion(_) => {
                return Err(CompileError::new(
                    "alvo de atribuição TypeScript deve ser transpilado antes",
                ));
            }
            StaticMemberExpression(member) => self.assign_static_member(member)?,
            ComputedMemberExpression(member) => self.assign_computed_member(member)?,
            PrivateFieldExpression(member) => self.assign_private_member(member)?,
            ArrayAssignmentTarget(array) => self.assign_array_target(array)?,
            ObjectAssignmentTarget(object) => self.assign_object_target(object)?,
        }
        Ok(())
    }
}
