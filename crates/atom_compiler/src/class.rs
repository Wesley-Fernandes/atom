//! Compilação de classes: construtor, protótipo, métodos, getters/setters,
//! campos de instância/estáticos e `extends`/`super`.

use std::rc::Rc;

use atom_bytecode::{BytecodeBuilder, FunctionInfo, Op};
use oxc_ast::ast::*;

use crate::FnKind;
use crate::context::{CResult, CompileError, Compiler};

struct FieldDef<'b, 'a> {
    key: &'b PropertyKey<'a>,
    computed: bool,
    value: Option<&'b Expression<'a>>,
}

impl<'b, 'a> Compiler<'b, 'a> {
    /// Compila uma declaração ou expressão de classe; o construtor fica no
    /// acumulador.
    pub fn compile_class(&mut self, class: &'b Class<'a>) -> CResult<()> {
        let class_expression_name = (class.r#type == ClassType::ClassExpression)
            .then_some(class.id.as_ref())
            .flatten();
        let class_expression_name_key = class_expression_name.map(|id| {
            let key = self.name(id.name.as_str());
            self.emit_at(Op::PushScope, &[]);
            self.depth += 1;
            self.emit_at(Op::DeclareLet, &[key]);
            key
        });
        let super_reg = match &class.super_class {
            Some(expr) => Some(self.eval_to_reg(expr)?),
            None => None,
        };
        let constructor_method = class.body.body.iter().find_map(|element| match element {
            ClassElement::MethodDefinition(method)
                if method.kind == MethodDefinitionKind::Constructor =>
            {
                Some(method)
            }
            _ => None,
        });
        let constructor_info = match constructor_method {
            Some(method) => {
                let kind = if super_reg.is_some() {
                    FnKind::DerivedConstructor
                } else {
                    FnKind::Constructor
                };
                self.compile_function(&method.value, kind)?
            }
            None => Rc::new(synthesize_constructor(super_reg.is_some())),
        };
        let constructor_index = self.builder.add_function(constructor_info);
        self.emit_at(Op::CreateClosure, &[constructor_index]);
        let constructor = self.store_acc();
        if let Some(name) = class_expression_name_key {
            self.emit_at(Op::LoadReg, &[u32::from(constructor)]);
            self.emit_at(Op::InitName, &[name]);
        }
        if let Some(super_reg) = super_reg {
            self.emit_at(Op::LoadReg, &[u32::from(super_reg)]);
            self.emit_at(Op::SetProto, &[u32::from(constructor)]);
        }
        let prototype = self.builder.alloc_reg();
        self.emit_at(Op::NewObject, &[]);
        self.emit_at(Op::StoreReg, &[u32::from(prototype)]);
        if let Some(super_reg) = super_reg {
            self.emit_at(Op::LoadReg, &[u32::from(super_reg)]);
            let key = self.name("prototype");
            let fb = u32::from(self.builder.alloc_feedback());
            self.emit_at(Op::GetProp, &[u32::from(super_reg), key, fb]);
            self.emit_at(Op::SetProto, &[u32::from(prototype)]);
        }
        self.emit_at(Op::SetHome, &[u32::from(constructor), u32::from(prototype)]);
        self.emit_at(Op::LoadReg, &[u32::from(prototype)]);
        let prototype_key = self.name("prototype");
        self.emit_at(Op::DefineProp, &[u32::from(constructor), prototype_key]);
        self.emit_at(Op::LoadReg, &[u32::from(constructor)]);
        let constructor_key = self.name("constructor");
        self.emit_at(Op::DefineProp, &[u32::from(prototype), constructor_key]);

        let mut instance_fields: Vec<FieldDef<'b, 'a>> = Vec::new();
        for element in &class.body.body {
            match element {
                ClassElement::MethodDefinition(method) => {
                    if method.kind == MethodDefinitionKind::Constructor {
                        continue;
                    }
                    let home = if method.r#static {
                        constructor
                    } else {
                        prototype
                    };
                    let info = self.compile_function(&method.value, FnKind::Method)?;
                    let index = self.builder.add_function(info);
                    self.emit_at(Op::CreateClosure, &[index]);
                    let function = self.store_acc();
                    self.emit_at(Op::SetHome, &[u32::from(function), u32::from(home)]);
                    if method.computed {
                        self.compile_property_key_expr(&method.key)?;
                        let key = self.store_acc();
                        self.emit_at(Op::LoadReg, &[u32::from(function)]);
                        match method.kind {
                            MethodDefinitionKind::Get => self.emit_at(
                                Op::DefineGetterComputed,
                                &[u32::from(home), u32::from(key)],
                            ),
                            MethodDefinitionKind::Set => self.emit_at(
                                Op::DefineSetterComputed,
                                &[u32::from(home), u32::from(key)],
                            ),
                            _ => self.emit_at(Op::DefineElem, &[u32::from(home), u32::from(key)]),
                        };
                        self.builder.free_reg(key);
                    } else {
                        let key = self.key_index(&method.key)?;
                        self.emit_at(Op::LoadReg, &[u32::from(function)]);
                        match method.kind {
                            MethodDefinitionKind::Get => {
                                self.emit_at(Op::DefineGetter, &[u32::from(home), key])
                            }
                            MethodDefinitionKind::Set => {
                                self.emit_at(Op::DefineSetter, &[u32::from(home), key])
                            }
                            _ => self.emit_at(Op::DefineProp, &[u32::from(home), key]),
                        };
                    }
                    self.builder.free_reg(function);
                }
                ClassElement::PropertyDefinition(field) => {
                    if field.r#static {
                        self.compile_static_field(field, constructor)?;
                    } else {
                        instance_fields.push(FieldDef {
                            key: &field.key,
                            computed: field.computed,
                            value: field.value.as_ref(),
                        });
                    }
                }
                ClassElement::StaticBlock(block) => {
                    self.compile_static_block(block, constructor)?;
                }
                ClassElement::AccessorProperty(_) => {
                    return Err(CompileError::new("auto-accessor de classe não suportado"));
                }
                ClassElement::TSIndexSignature(_) => {}
            }
        }
        if !instance_fields.is_empty() {
            let fields_info = self.compile_fields_initializer(&instance_fields)?;
            let index = self.builder.add_function(fields_info);
            self.emit_at(Op::CreateClosure, &[index]);
            let key = self.name("\u{0}fields");
            self.emit_at(Op::DefineProp, &[u32::from(constructor), key]);
        }
        if class.r#type == ClassType::ClassDeclaration {
            if let Some(id) = &class.id {
                self.emit_at(Op::LoadReg, &[u32::from(constructor)]);
                if let Some(loc) = self.binding_decl_loc(id.span) {
                    self.emit_init_binding(loc);
                } else {
                    let name = self.name(id.name.as_str());
                    self.emit_at(Op::InitName, &[name]);
                }
            }
        }
        self.emit_at(Op::LoadReg, &[u32::from(constructor)]);
        if class_expression_name_key.is_some() {
            self.emit_at(Op::PopScope, &[]);
            self.depth -= 1;
        }
        self.builder.free_reg(prototype);
        self.builder.free_reg(constructor);
        if let Some(super_reg) = super_reg {
            self.builder.free_reg(super_reg);
        }
        Ok(())
    }

    fn compile_static_field(
        &mut self,
        field: &'b PropertyDefinition<'a>,
        constructor: u16,
    ) -> CResult<()> {
        let mut key_reg = None;
        let key_const = if field.computed {
            self.compile_property_key_expr(&field.key)?;
            key_reg = Some(self.store_acc());
            None
        } else {
            Some(self.key_index(&field.key)?)
        };
        match &field.value {
            Some(value) => self.compile_expr(value)?,
            None => {
                self.emit_at(Op::LoadUndefined, &[]);
            }
        }
        if let Some(key_reg) = key_reg {
            self.emit_at(
                Op::DefineElem,
                &[u32::from(constructor), u32::from(key_reg)],
            );
            self.builder.free_reg(key_reg);
        } else if let Some(key) = key_const {
            self.emit_at(Op::DefineProp, &[u32::from(constructor), key]);
        }
        Ok(())
    }

    fn compile_static_block(
        &mut self,
        block: &'b StaticBlock<'a>,
        _constructor: u16,
    ) -> CResult<()> {
        self.emit_at(Op::PushScope, &[]);
        self.depth += 1;
        self.predeclare_lexical(&block.body)?;
        self.hoist_functions(&block.body)?;
        for statement in &block.body {
            self.compile_stmt(statement)?;
        }
        self.emit_at(Op::PopScope, &[]);
        self.depth -= 1;
        Ok(())
    }

    fn compile_fields_initializer(
        &mut self,
        fields: &[FieldDef<'b, 'a>],
    ) -> CResult<Rc<FunctionInfo>> {
        let mut inner = Compiler::new("<fields>", self.source, true);
        inner.in_function = true;
        inner.scope_ctx = self.scope_ctx.clone();
        inner.slot_excluded = self.slot_excluded;
        for field in fields {
            let obj = inner.builder.alloc_reg();
            inner.emit_at(Op::LoadThis, &[]);
            inner.emit_at(Op::StoreReg, &[u32::from(obj)]);
            let mut key_reg = None;
            let key_const = if field.computed {
                inner.compile_property_key_expr(field.key)?;
                key_reg = Some(inner.store_acc());
                None
            } else {
                Some(inner.key_index(field.key)?)
            };
            match field.value {
                Some(value) => inner.compile_expr(value)?,
                None => {
                    inner.emit_at(Op::LoadUndefined, &[]);
                }
            }
            if let Some(key_reg) = key_reg {
                inner.emit_at(Op::DefineElem, &[u32::from(obj), u32::from(key_reg)]);
                inner.builder.free_reg(key_reg);
            } else if let Some(key) = key_const {
                inner.emit_at(Op::DefineProp, &[u32::from(obj), key]);
            }
            inner.builder.free_reg(obj);
        }
        inner.emit_at(Op::LoadUndefined, &[]);
        inner.emit_at(Op::Return, &[]);
        let exceptions = inner.seal_exceptions();
        Ok(Rc::new(inner.builder.finish(exceptions)))
    }
}

fn synthesize_constructor(derived: bool) -> FunctionInfo {
    let mut builder = BytecodeBuilder::new("constructor");
    builder.is_constructor = true;
    builder.is_derived_constructor = derived;
    builder.strict = true;
    if derived {
        let args = builder.alloc_reg();
        builder.emit(Op::RestArgs, &[0]);
        builder.emit(Op::StoreReg, &[u32::from(args)]);
        let fb = builder.alloc_feedback();
        builder.emit(Op::SuperCall, &[u32::from(args), u32::from(fb)]);
    }
    builder.emit(Op::LoadUndefined, &[]);
    builder.emit(Op::Return, &[]);
    builder.finish(Vec::new())
}
