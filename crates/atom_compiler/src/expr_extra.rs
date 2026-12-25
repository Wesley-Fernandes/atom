//! Expressões compostas: chamadas, `new`, objetos, arrays, templates e
//! encadeamento opcional.

use atom_bytecode::Op;
use oxc_ast::ast::*;

use crate::context::{CResult, CompileError, Compiler};

impl<'b, 'a> Compiler<'b, 'a> {
    /// Compila uma chamada; `construct` indica `new`.
    pub fn compile_call(&mut self, call: &'b CallExpression<'a>, construct: bool) -> CResult<()> {
        if !construct && matches!(call.callee, Expression::Super(_)) {
            return self.compile_super_call(&call.arguments);
        }
        let (func_reg, this_reg, cleanup) = self.compile_callee(&call.callee, construct)?;
        if call.optional && !construct {
            self.optional_check()?;
        }
        let has_spread = call
            .arguments
            .iter()
            .any(|arg| matches!(arg, Argument::SpreadElement(_)));
        let fb = u32::from(self.builder.alloc_feedback());
        if has_spread {
            let arr = self.compile_arguments_array(&call.arguments)?;
            if construct {
                self.emit_at(
                    Op::ConstructSpread,
                    &[u32::from(func_reg), u32::from(arr), fb],
                );
            } else {
                self.emit_at(
                    Op::CallSpread,
                    &[u32::from(func_reg), u32::from(this_reg), u32::from(arr), fb],
                );
            }
            self.builder.free_reg(arr);
        } else {
            let argc = u16::try_from(call.arguments.len())
                .map_err(|_| CompileError::new("argumentos demais"))?;
            let first = self.builder.alloc_regs(argc);
            for (index, arg) in call.arguments.iter().enumerate() {
                self.compile_argument_expr(arg)?;
                self.emit_at(Op::StoreReg, &[u32::from(first + index as u16)]);
            }
            if construct {
                self.emit_at(
                    Op::Construct,
                    &[u32::from(func_reg), u32::from(first), u32::from(argc), fb],
                );
            } else {
                self.emit_at(
                    Op::Call,
                    &[
                        u32::from(func_reg),
                        u32::from(this_reg),
                        u32::from(first),
                        u32::from(argc),
                        fb,
                    ],
                );
            }
            self.builder.free_regs(first, argc);
        }
        self.free_cleanup(cleanup);
        Ok(())
    }

    /// Compila o callee, devolvendo registradores de função e `this`.
    fn compile_callee(
        &mut self,
        callee: &'b Expression<'a>,
        construct: bool,
    ) -> CResult<(u16, u16, Vec<u16>)> {
        let mut cleanup = Vec::new();
        if construct {
            self.compile_expr(callee)?;
            let func = self.store_acc();
            cleanup.push(func);
            let this = self.builder.alloc_reg();
            cleanup.push(this);
            self.emit_at(Op::LoadUndefined, &[]);
            self.emit_at(Op::StoreReg, &[u32::from(this)]);
            return Ok((func, this, cleanup));
        }
        match callee {
            Expression::StaticMemberExpression(member)
                if matches!(member.object, Expression::Super(_)) =>
            {
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetSuperProp, &[key, fb]);
                let func = self.store_acc();
                cleanup.push(func);
                let this = self.builder.alloc_reg();
                cleanup.push(this);
                self.emit_at(Op::LoadThis, &[]);
                self.emit_at(Op::StoreReg, &[u32::from(this)]);
                Ok((func, this, cleanup))
            }
            Expression::ComputedMemberExpression(member)
                if matches!(member.object, Expression::Super(_)) =>
            {
                let key = self.eval_to_reg(&member.expression)?;
                cleanup.push(key);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetSuperElem, &[u32::from(key), fb]);
                let func = self.store_acc();
                cleanup.push(func);
                let this = self.builder.alloc_reg();
                cleanup.push(this);
                self.emit_at(Op::LoadThis, &[]);
                self.emit_at(Op::StoreReg, &[u32::from(this)]);
                Ok((func, this, cleanup))
            }
            Expression::StaticMemberExpression(member) => {
                self.compile_expr(&member.object)?;
                if member.optional {
                    self.optional_check()?;
                }
                let obj = self.store_acc();
                cleanup.push(obj);
                let key = self.name(member.property.name.as_str());
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
                let func = self.store_acc();
                cleanup.push(func);
                Ok((func, obj, cleanup))
            }
            Expression::ComputedMemberExpression(member) => {
                self.compile_expr(&member.object)?;
                if member.optional {
                    self.optional_check()?;
                }
                let obj = self.store_acc();
                cleanup.push(obj);
                self.compile_expr(&member.expression)?;
                let key = self.store_acc();
                cleanup.push(key);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key), fb]);
                let func = self.store_acc();
                cleanup.push(func);
                Ok((func, obj, cleanup))
            }
            Expression::Super(super_node) => {
                // `super(...)` em construtor derivado: argumentos são lidos
                // por um array dinâmico montado em tempo de compilação abaixo.
                let _ = super_node;
                let func = self.store_acc();
                cleanup.push(func);
                let this = self.builder.alloc_reg();
                cleanup.push(this);
                self.emit_at(Op::LoadUndefined, &[]);
                self.emit_at(Op::StoreReg, &[u32::from(this)]);
                Ok((func, this, cleanup))
            }
            other => {
                self.compile_expr(other)?;
                let func = self.store_acc();
                cleanup.push(func);
                let this = self.builder.alloc_reg();
                cleanup.push(this);
                self.emit_at(Op::LoadUndefined, &[]);
                self.emit_at(Op::StoreReg, &[u32::from(this)]);
                Ok((func, this, cleanup))
            }
        }
    }

    fn free_cleanup(&mut self, cleanup: Vec<u16>) {
        for reg in cleanup {
            self.builder.free_reg(reg);
        }
    }

    fn compile_arguments_array(&mut self, arguments: &'b [Argument<'a>]) -> CResult<u16> {
        let arr = self.builder.alloc_reg();
        self.emit_at(Op::NewArray, &[]);
        self.emit_at(Op::StoreReg, &[u32::from(arr)]);
        for arg in arguments {
            match arg {
                Argument::SpreadElement(spread) => {
                    let src = self.eval_to_reg(&spread.argument)?;
                    self.emit_at(Op::ArraySpread, &[u32::from(arr), u32::from(src)]);
                    self.builder.free_reg(src);
                }
                other => {
                    self.compile_argument_expr(other)?;
                    self.emit_at(Op::ArrayAppend, &[u32::from(arr)]);
                }
            }
        }
        Ok(arr)
    }

    /// Compila uma chamada `super(...)` com os argumentos dados.
    pub fn compile_super_call(&mut self, arguments: &'b [Argument<'a>]) -> CResult<()> {
        let arr = self.compile_arguments_array(arguments)?;
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::SuperCall, &[u32::from(arr), fb]);
        self.builder.free_reg(arr);
        Ok(())
    }

    /// Compila `new`.
    pub fn compile_new(&mut self, new_expr: &'b NewExpression<'a>) -> CResult<()> {
        self.compile_expr(&new_expr.callee)?;
        let func = self.store_acc();
        let has_spread = new_expr
            .arguments
            .iter()
            .any(|arg| matches!(arg, Argument::SpreadElement(_)));
        let fb = u32::from(self.builder.alloc_feedback());
        if has_spread {
            let arr = self.compile_arguments_array(&new_expr.arguments)?;
            self.emit_at(Op::ConstructSpread, &[u32::from(func), u32::from(arr), fb]);
            self.builder.free_reg(arr);
        } else {
            let argc = u16::try_from(new_expr.arguments.len())
                .map_err(|_| CompileError::new("argumentos demais"))?;
            let first = self.builder.alloc_regs(argc);
            for (index, arg) in new_expr.arguments.iter().enumerate() {
                self.compile_argument_expr(arg)?;
                self.emit_at(Op::StoreReg, &[u32::from(first + index as u16)]);
            }
            self.emit_at(
                Op::Construct,
                &[u32::from(func), u32::from(first), u32::from(argc), fb],
            );
            self.builder.free_regs(first, argc);
        }
        self.builder.free_reg(func);
        Ok(())
    }

    /// Compila um array literal.
    pub fn compile_array(&mut self, array: &'b ArrayExpression<'a>) -> CResult<()> {
        let arr = self.builder.alloc_reg();
        self.emit_at(Op::NewArray, &[]);
        self.emit_at(Op::StoreReg, &[u32::from(arr)]);
        for element in &array.elements {
            match element {
                ArrayExpressionElement::Elision(_) => {
                    self.emit_at(Op::ArrayAppendHole, &[u32::from(arr)]);
                }
                ArrayExpressionElement::SpreadElement(spread) => {
                    let src = self.eval_to_reg(&spread.argument)?;
                    self.emit_at(Op::ArraySpread, &[u32::from(arr), u32::from(src)]);
                    self.builder.free_reg(src);
                }
                other => {
                    self.compile_array_element_expr(other)?;
                    self.emit_at(Op::ArrayAppend, &[u32::from(arr)]);
                }
            }
        }
        self.emit_at(Op::LoadReg, &[u32::from(arr)]);
        self.builder.free_reg(arr);
        Ok(())
    }

    /// Compila um objeto literal.
    pub fn compile_object(&mut self, object: &'b ObjectExpression<'a>) -> CResult<()> {
        let obj = self.builder.alloc_reg();
        self.emit_at(Op::NewObject, &[]);
        self.emit_at(Op::StoreReg, &[u32::from(obj)]);
        for property in &object.properties {
            match property {
                ObjectPropertyKind::SpreadProperty(spread) => {
                    let src = self.eval_to_reg(&spread.argument)?;
                    self.emit_at(Op::ObjectSpread, &[u32::from(obj), u32::from(src)]);
                    self.builder.free_reg(src);
                }
                ObjectPropertyKind::ObjectProperty(prop) => {
                    self.compile_object_property(prop, obj)?;
                }
            }
        }
        self.emit_at(Op::LoadReg, &[u32::from(obj)]);
        self.builder.free_reg(obj);
        Ok(())
    }

    fn compile_object_property(&mut self, prop: &'b ObjectProperty<'a>, obj: u16) -> CResult<()> {
        let mut key_reg: Option<u16> = None;
        let key_const: Option<u32> = if prop.computed {
            self.compile_property_key_expr(&prop.key)?;
            key_reg = Some(self.store_acc());
            None
        } else {
            Some(self.key_index(&prop.key)?)
        };
        self.compile_expr(&prop.value)?;
        if prop.method || matches!(prop.kind, PropertyKind::Get | PropertyKind::Set) {
            let func = self.store_acc();
            self.emit_at(Op::SetHome, &[u32::from(func), u32::from(obj)]);
            self.emit_at(Op::LoadReg, &[u32::from(func)]);
            self.builder.free_reg(func);
        }
        match prop.kind {
            PropertyKind::Init => {
                if let Some(key_reg) = key_reg {
                    self.emit_at(Op::DefineElem, &[u32::from(obj), u32::from(key_reg)]);
                } else if let Some(key) = key_const {
                    self.emit_at(Op::DefineProp, &[u32::from(obj), key]);
                }
            }
            PropertyKind::Get => {
                if let Some(key_reg) = key_reg {
                    self.emit_at(
                        Op::DefineGetterComputed,
                        &[u32::from(obj), u32::from(key_reg)],
                    );
                } else if let Some(key) = key_const {
                    self.emit_at(Op::DefineGetter, &[u32::from(obj), key]);
                }
            }
            PropertyKind::Set => {
                if let Some(key_reg) = key_reg {
                    self.emit_at(
                        Op::DefineSetterComputed,
                        &[u32::from(obj), u32::from(key_reg)],
                    );
                } else if let Some(key) = key_const {
                    self.emit_at(Op::DefineSetter, &[u32::from(obj), key]);
                }
            }
        }
        if let Some(key_reg) = key_reg {
            self.builder.free_reg(key_reg);
        }
        Ok(())
    }

    /// Compila template literal: concatena quasis e expressões.
    pub fn compile_template(&mut self, template: &'b TemplateLiteral<'a>) -> CResult<()> {
        let result = self.builder.alloc_reg();
        let first = template
            .quasis
            .first()
            .map(TemplateElement::cooked_text)
            .unwrap_or_default();
        let index = self.builder.string_constant(&first);
        self.emit_at(Op::LoadConst, &[index]);
        self.emit_at(Op::StoreReg, &[u32::from(result)]);
        for (position, expression) in template.expressions.iter().enumerate() {
            self.compile_expr(expression)?;
            self.emit_at(Op::ToString, &[]);
            self.emit_at(Op::Add, &[u32::from(result)]);
            self.emit_at(Op::StoreReg, &[u32::from(result)]);
            if let Some(quasi) = template.quasis.get(position + 1) {
                let text = quasi.cooked_text();
                let index = self.builder.string_constant(&text);
                self.emit_at(Op::LoadConst, &[index]);
                self.emit_at(Op::Add, &[u32::from(result)]);
                self.emit_at(Op::StoreReg, &[u32::from(result)]);
            }
        }
        self.emit_at(Op::LoadReg, &[u32::from(result)]);
        self.builder.free_reg(result);
        Ok(())
    }

    /// Compila template marcado (`tag\`...\``): monta o array de strings e chama.
    pub fn compile_tagged_template(
        &mut self,
        tagged: &'b TaggedTemplateExpression<'a>,
    ) -> CResult<()> {
        let (func, this, cleanup) = self.compile_callee(&tagged.tag, false)?;
        let strings = self.builder.alloc_reg();
        self.emit_at(Op::NewArray, &[]);
        self.emit_at(Op::StoreReg, &[u32::from(strings)]);
        let raw = self.builder.alloc_reg();
        self.emit_at(Op::NewArray, &[]);
        self.emit_at(Op::StoreReg, &[u32::from(raw)]);
        for quasi in &tagged.quasi.quasis {
            let cooked = quasi.cooked_text();
            let cooked_index = self.builder.string_constant(&cooked);
            self.emit_at(Op::LoadConst, &[cooked_index]);
            self.emit_at(Op::ArrayAppend, &[u32::from(strings)]);
            let raw_text = quasi.value.raw.as_str().to_string();
            let raw_index = self.builder.string_constant(&raw_text);
            self.emit_at(Op::LoadConst, &[raw_index]);
            self.emit_at(Op::ArrayAppend, &[u32::from(raw)]);
        }
        self.emit_at(Op::LoadReg, &[u32::from(raw)]);
        let raw_key = self.name("raw");
        self.emit_at(Op::DefineProp, &[u32::from(strings), raw_key]);
        self.builder.free_reg(raw);
        let argc = 1 + tagged.quasi.expressions.len();
        let argc_u16 = u16::try_from(argc).map_err(|_| CompileError::new("argumentos demais"))?;
        let first = self.builder.alloc_regs(argc_u16);
        self.emit_at(Op::LoadReg, &[u32::from(strings)]);
        self.emit_at(Op::StoreReg, &[u32::from(first)]);
        for (position, expr) in tagged.quasi.expressions.iter().enumerate() {
            self.compile_expr(expr)?;
            self.emit_at(Op::StoreReg, &[u32::from(first + 1 + position as u16)]);
        }
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(
            Op::Call,
            &[
                u32::from(func),
                u32::from(this),
                u32::from(first),
                u32::from(argc_u16),
                fb,
            ],
        );
        self.builder.free_regs(first, argc_u16);
        self.builder.free_reg(strings);
        self.free_cleanup(cleanup);
        Ok(())
    }
}

trait TemplateText {
    fn cooked_text(&self) -> String;
}

impl TemplateText for TemplateElement<'_> {
    fn cooked_text(&self) -> String {
        match &self.value.cooked {
            Some(text) => text.as_str().to_string(),
            None => self.value.raw.as_str().to_string(),
        }
    }
}
