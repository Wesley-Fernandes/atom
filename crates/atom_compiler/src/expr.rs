//! Compilação de expressões para bytecode (acumulador como resultado).

use atom_bytecode::Op;
use oxc_ast::ast::*;

use crate::FnKind;
use crate::context::{CResult, CompileError, Compiler};
use crate::expr_ops::span_of_expr;

/// Referência unificada para expressões e argumentos de chamada.
pub enum ExprNode<'x, 'a> {
    BooleanLiteral(&'x BooleanLiteral),
    NullLiteral,
    NumericLiteral(&'x NumericLiteral<'a>),
    BigIntLiteral(&'x BigIntLiteral<'a>),
    RegExpLiteral(&'x RegExpLiteral<'a>),
    StringLiteral(&'x StringLiteral<'a>),
    TemplateLiteral(&'x TemplateLiteral<'a>),
    Identifier(&'x IdentifierReference<'a>),
    MetaProperty(&'x MetaProperty<'a>),
    Super,
    ArrayExpression(&'x ArrayExpression<'a>),
    ArrowFunctionExpression(&'x ArrowFunctionExpression<'a>),
    AssignmentExpression(&'x AssignmentExpression<'a>),
    AwaitExpression(&'x AwaitExpression<'a>),
    BinaryExpression(&'x BinaryExpression<'a>),
    CallExpression(&'x CallExpression<'a>),
    ChainExpression(&'x ChainExpression<'a>),
    ClassExpression(&'x Class<'a>),
    ConditionalExpression(&'x ConditionalExpression<'a>),
    FunctionExpression(&'x Function<'a>),
    ImportExpression,
    LogicalExpression(&'x LogicalExpression<'a>),
    NewExpression(&'x NewExpression<'a>),
    ObjectExpression(&'x ObjectExpression<'a>),
    ParenthesizedExpression(&'x ParenthesizedExpression<'a>),
    SequenceExpression(&'x SequenceExpression<'a>),
    TaggedTemplateExpression(&'x TaggedTemplateExpression<'a>),
    ThisExpression,
    UnaryExpression(&'x UnaryExpression<'a>),
    UpdateExpression(&'x UpdateExpression<'a>),
    YieldExpression(&'x YieldExpression<'a>),
    PrivateInExpression(&'x PrivateInExpression<'a>),
    JSXElement,
    JSXFragment,
    TSAsExpression(&'x TSAsExpression<'a>),
    TSSatisfiesExpression(&'x TSSatisfiesExpression<'a>),
    TSTypeAssertion(&'x TSTypeAssertion<'a>),
    TSNonNullExpression(&'x TSNonNullExpression<'a>),
    TSInstantiationExpression(&'x TSInstantiationExpression<'a>),
    V8IntrinsicExpression,
    ComputedMemberExpression(&'x ComputedMemberExpression<'a>),
    StaticMemberExpression(&'x StaticMemberExpression<'a>),
    PrivateFieldExpression(&'x PrivateFieldExpression<'a>),
}

macro_rules! to_node {
    ($value:expr, $Enum:ident) => {{
        #[allow(unreachable_patterns)]
        match $value {
            oxc_ast::ast::$Enum::BooleanLiteral(x) => ExprNode::BooleanLiteral(x),
            oxc_ast::ast::$Enum::NullLiteral(x) => {
                let _ = x;
                ExprNode::NullLiteral
            }
            oxc_ast::ast::$Enum::NumericLiteral(x) => ExprNode::NumericLiteral(x),
            oxc_ast::ast::$Enum::BigIntLiteral(x) => ExprNode::BigIntLiteral(x),
            oxc_ast::ast::$Enum::RegExpLiteral(x) => ExprNode::RegExpLiteral(x),
            oxc_ast::ast::$Enum::StringLiteral(x) => ExprNode::StringLiteral(x),
            oxc_ast::ast::$Enum::TemplateLiteral(x) => ExprNode::TemplateLiteral(x),
            oxc_ast::ast::$Enum::Identifier(x) => ExprNode::Identifier(x),
            oxc_ast::ast::$Enum::MetaProperty(x) => ExprNode::MetaProperty(x),
            oxc_ast::ast::$Enum::Super(x) => {
                let _ = x;
                ExprNode::Super
            }
            oxc_ast::ast::$Enum::ArrayExpression(x) => ExprNode::ArrayExpression(x),
            oxc_ast::ast::$Enum::ArrowFunctionExpression(x) => ExprNode::ArrowFunctionExpression(x),
            oxc_ast::ast::$Enum::AssignmentExpression(x) => ExprNode::AssignmentExpression(x),
            oxc_ast::ast::$Enum::AwaitExpression(x) => ExprNode::AwaitExpression(x),
            oxc_ast::ast::$Enum::BinaryExpression(x) => ExprNode::BinaryExpression(x),
            oxc_ast::ast::$Enum::CallExpression(x) => ExprNode::CallExpression(x),
            oxc_ast::ast::$Enum::ChainExpression(x) => ExprNode::ChainExpression(x),
            oxc_ast::ast::$Enum::ClassExpression(x) => ExprNode::ClassExpression(x),
            oxc_ast::ast::$Enum::ConditionalExpression(x) => ExprNode::ConditionalExpression(x),
            oxc_ast::ast::$Enum::FunctionExpression(x) => ExprNode::FunctionExpression(x),
            oxc_ast::ast::$Enum::ImportExpression(x) => {
                let _ = x;
                ExprNode::ImportExpression
            }
            oxc_ast::ast::$Enum::LogicalExpression(x) => ExprNode::LogicalExpression(x),
            oxc_ast::ast::$Enum::NewExpression(x) => ExprNode::NewExpression(x),
            oxc_ast::ast::$Enum::ObjectExpression(x) => ExprNode::ObjectExpression(x),
            oxc_ast::ast::$Enum::ParenthesizedExpression(x) => ExprNode::ParenthesizedExpression(x),
            oxc_ast::ast::$Enum::SequenceExpression(x) => ExprNode::SequenceExpression(x),
            oxc_ast::ast::$Enum::TaggedTemplateExpression(x) => {
                ExprNode::TaggedTemplateExpression(x)
            }
            oxc_ast::ast::$Enum::ThisExpression(x) => {
                let _ = x;
                ExprNode::ThisExpression
            }
            oxc_ast::ast::$Enum::UnaryExpression(x) => ExprNode::UnaryExpression(x),
            oxc_ast::ast::$Enum::UpdateExpression(x) => ExprNode::UpdateExpression(x),
            oxc_ast::ast::$Enum::YieldExpression(x) => ExprNode::YieldExpression(x),
            oxc_ast::ast::$Enum::PrivateInExpression(x) => ExprNode::PrivateInExpression(x),
            oxc_ast::ast::$Enum::JSXElement(x) => {
                let _ = x;
                ExprNode::JSXElement
            }
            oxc_ast::ast::$Enum::JSXFragment(x) => {
                let _ = x;
                ExprNode::JSXFragment
            }
            oxc_ast::ast::$Enum::TSAsExpression(x) => ExprNode::TSAsExpression(x),
            oxc_ast::ast::$Enum::TSSatisfiesExpression(x) => ExprNode::TSSatisfiesExpression(x),
            oxc_ast::ast::$Enum::TSTypeAssertion(x) => ExprNode::TSTypeAssertion(x),
            oxc_ast::ast::$Enum::TSNonNullExpression(x) => ExprNode::TSNonNullExpression(x),
            oxc_ast::ast::$Enum::TSInstantiationExpression(x) => {
                ExprNode::TSInstantiationExpression(x)
            }
            oxc_ast::ast::$Enum::V8IntrinsicExpression(x) => {
                let _ = x;
                ExprNode::V8IntrinsicExpression
            }
            oxc_ast::ast::$Enum::ComputedMemberExpression(x) => {
                ExprNode::ComputedMemberExpression(x)
            }
            oxc_ast::ast::$Enum::StaticMemberExpression(x) => ExprNode::StaticMemberExpression(x),
            oxc_ast::ast::$Enum::PrivateFieldExpression(x) => ExprNode::PrivateFieldExpression(x),
            _ => return Err(CompileError::new("expressão não suportada pelo compilador")),
        }
    }};
}

impl<'b, 'a> Compiler<'b, 'a> {
    /// Compila uma expressão; o resultado fica no acumulador.
    pub fn compile_expr(&mut self, expr: &'b Expression<'a>) -> CResult<()> {
        self.mark(crate::context::span_of(expr));
        let node = to_node!(expr, Expression);
        self.compile_node(node)
    }

    /// Compila um argumento de chamada (sem spread).
    pub fn compile_argument_expr(&mut self, arg: &'b Argument<'a>) -> CResult<()> {
        let node = to_node!(arg, Argument);
        self.compile_node(node)
    }

    /// Compila um elemento de array que é uma expressão (não spread/elision).
    pub(crate) fn compile_array_element_expr(
        &mut self,
        element: &'b ArrayExpressionElement<'a>,
    ) -> CResult<()> {
        match element {
            ArrayExpressionElement::SpreadElement(_) | ArrayExpressionElement::Elision(_) => {
                Err(CompileError::new("elemento spread/elision inesperado"))
            }
            other => {
                let node = to_node!(other, ArrayExpressionElement);
                self.compile_node(node)
            }
        }
    }

    /// Compila a expressão de um `export default` (sem função/classe).
    pub(crate) fn compile_export_default_expr(
        &mut self,
        kind: &'b ExportDefaultDeclarationKind<'a>,
    ) -> CResult<()> {
        match kind {
            ExportDefaultDeclarationKind::FunctionDeclaration(_)
            | ExportDefaultDeclarationKind::ClassDeclaration(_)
            | ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => {
                Err(CompileError::new("declaração tratada fora da expressão"))
            }
            other => {
                let node = to_node!(other, ExportDefaultDeclarationKind);
                self.compile_node(node)
            }
        }
    }

    /// Compila a expressão de inicialização de um `for` (não declaração).
    pub(crate) fn compile_for_init_expr(&mut self, init: &'b ForStatementInit<'a>) -> CResult<()> {
        match init {
            ForStatementInit::VariableDeclaration(_) => {
                Err(CompileError::new("declaração tratada fora da expressão"))
            }
            other => {
                let node = to_node!(other, ForStatementInit);
                self.compile_node(node)
            }
        }
    }

    /// Compila uma chave de propriedade computada (ou estática) como expressão.
    pub(crate) fn compile_property_key_expr(&mut self, key: &'b PropertyKey<'a>) -> CResult<()> {
        match key {
            PropertyKey::StaticIdentifier(name) => {
                let index = self.name(name.name.as_str());
                self.emit_at(Op::LoadConst, &[index]);
                Ok(())
            }
            PropertyKey::PrivateIdentifier(name) => {
                let mangled = format!("\u{0}#{}", name.name.as_str());
                let index = self.name(&mangled);
                self.emit_at(Op::LoadConst, &[index]);
                Ok(())
            }
            other => {
                let node = to_node!(other, PropertyKey);
                self.compile_node(node)
            }
        }
    }

    pub(crate) fn compile_node(&mut self, node: ExprNode<'b, 'a>) -> CResult<()> {
        match node {
            ExprNode::BooleanLiteral(lit) => {
                self.emit_at(
                    if lit.value {
                        Op::LoadTrue
                    } else {
                        Op::LoadFalse
                    },
                    &[],
                );
            }
            ExprNode::NullLiteral => {
                self.emit_at(Op::LoadNull, &[]);
            }
            ExprNode::NumericLiteral(lit) => {
                let index = self.builder.number_constant(lit.value);
                self.emit_at(Op::LoadConst, &[index]);
            }
            ExprNode::StringLiteral(lit) => {
                let units: Vec<u16> = lit.value.as_str().encode_utf16().collect();
                let index = self.builder.units_constant(&units);
                self.emit_at(Op::LoadConst, &[index]);
            }
            ExprNode::BigIntLiteral(lit) => {
                let text = lit.value.as_str();
                let index = self.builder.bigint_constant(text);
                self.emit_at(Op::LoadConst, &[index]);
            }
            ExprNode::RegExpLiteral(lit) => {
                let name_idx = self.name("RegExp");
                self.emit_at(Op::LoadName, &[name_idx]);
                let func = self.store_acc();
                let first = self.builder.alloc_regs(2);

                let pat_units: Vec<u16> = lit.regex.pattern.text.as_str().encode_utf16().collect();
                let pat_idx = self.builder.units_constant(&pat_units);
                self.emit_at(Op::LoadConst, &[pat_idx]);
                self.emit_at(Op::StoreReg, &[u32::from(first)]);

                let flags_str = lit.regex.flags.to_string();
                let flags_units: Vec<u16> = flags_str.encode_utf16().collect();
                let flags_idx = self.builder.units_constant(&flags_units);
                self.emit_at(Op::LoadConst, &[flags_idx]);
                self.emit_at(Op::StoreReg, &[u32::from(first + 1)]);

                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::Construct, &[u32::from(func), u32::from(first), 2, fb]);
                self.builder.free_regs(first, 2);
                self.builder.free_reg(func);
            }
            ExprNode::TemplateLiteral(template) => self.compile_template(template)?,
            ExprNode::Identifier(id) => {
                if id.name.as_str() == "undefined" {
                    self.emit_at(Op::LoadUndefined, &[]);
                } else if !self.emit_load_local_ref(id.span, id.name.as_str()) {
                    let index = self.name(id.name.as_str());
                    self.emit_at(Op::LoadName, &[index]);
                }
            }
            ExprNode::MetaProperty(meta) => {
                if meta.meta.name.as_str() == "new" && meta.property.name.as_str() == "target" {
                    self.emit_at(Op::LoadNewTarget, &[]);
                } else {
                    return Err(CompileError::new("meta propriedade não suportada"));
                }
            }
            ExprNode::Super => {
                return Err(CompileError::new("super isolado não é válido"));
            }
            ExprNode::ThisExpression => {
                self.emit_at(Op::LoadThis, &[]);
            }
            ExprNode::ArrayExpression(array) => self.compile_array(array)?,
            ExprNode::ObjectExpression(object) => self.compile_object(object)?,
            ExprNode::ArrowFunctionExpression(arrow) => {
                let info = self.compile_arrow(arrow)?;
                let index = self.builder.add_function(info);
                self.emit_at(Op::CreateClosure, &[index]);
            }
            ExprNode::FunctionExpression(func) => {
                let info = self.compile_function(func, FnKind::Expression)?;
                let index = self.builder.add_function(info);
                self.emit_at(Op::CreateClosure, &[index]);
            }
            ExprNode::ClassExpression(class) => self.compile_class(class)?,
            ExprNode::AssignmentExpression(assign) => self.compile_assignment(assign)?,
            ExprNode::AwaitExpression(await_expr) => {
                if !self.lower_await {
                    return Err(CompileError::new(
                        "await só é suportado dentro de função async",
                    ));
                }
                self.compile_expr(&await_expr.argument)?;
                self.emit_at(Op::Yield, &[]);
            }
            ExprNode::YieldExpression(yield_expr) => self.compile_yield(yield_expr)?,
            ExprNode::BinaryExpression(binary) => self.compile_binary(binary)?,
            ExprNode::LogicalExpression(logical) => self.compile_logical(logical)?,
            ExprNode::CallExpression(call) => self.compile_call(call, false)?,
            ExprNode::NewExpression(new_expr) => self.compile_new(new_expr)?,
            ExprNode::ChainExpression(chain) => self.compile_chain(chain)?,
            ExprNode::ConditionalExpression(cond) => {
                self.compile_expr(&cond.test)?;
                let jump_else = self.emit_jump(span_of_expr(&cond.test), Op::JumpIfFalse);
                self.compile_expr(&cond.consequent)?;
                let jump_end = self.emit_jump(span_of_expr(&cond.consequent), Op::Jump);
                self.patch_here(jump_else);
                self.compile_expr(&cond.alternate)?;
                self.patch_here(jump_end);
            }
            ExprNode::ParenthesizedExpression(paren) => {
                self.compile_expr(&paren.expression)?;
            }
            ExprNode::SequenceExpression(seq) => {
                for expr in &seq.expressions {
                    self.compile_expr(expr)?;
                }
            }
            ExprNode::UnaryExpression(unary) => self.compile_unary(unary)?,
            ExprNode::UpdateExpression(update) => self.compile_update(update)?,
            ExprNode::PrivateInExpression(private_in) => {
                let mangled = format!("\u{0}#{}", private_in.left.name.as_str());
                let key = self.name(&mangled);
                self.emit_at(Op::LoadConst, &[key]);
                let left = self.store_acc();
                self.compile_expr(&private_in.right)?;
                self.emit_at(Op::In, &[u32::from(left)]);
                self.builder.free_reg(left);
            }
            ExprNode::TaggedTemplateExpression(tagged) => self.compile_tagged_template(tagged)?,
            ExprNode::StaticMemberExpression(member) => self.compile_get_static(member)?,
            ExprNode::ComputedMemberExpression(member) => self.compile_get_computed(member)?,
            ExprNode::PrivateFieldExpression(member) => self.compile_get_private(member)?,
            ExprNode::TSAsExpression(node) => self.compile_expr(&node.expression)?,
            ExprNode::TSSatisfiesExpression(node) => self.compile_expr(&node.expression)?,
            ExprNode::TSNonNullExpression(node) => self.compile_expr(&node.expression)?,
            ExprNode::TSInstantiationExpression(node) => self.compile_expr(&node.expression)?,
            ExprNode::TSTypeAssertion(node) => self.compile_expr(&node.expression)?,
            ExprNode::ImportExpression => {
                return Err(CompileError::new("import() dinâmico ainda não suportado"));
            }
            ExprNode::JSXElement | ExprNode::JSXFragment => {
                return Err(CompileError::new(
                    "JSX deve ser transpilado antes da compilação",
                ));
            }
            ExprNode::V8IntrinsicExpression => {
                return Err(CompileError::new("intrínseco V8 não suportado"));
            }
        }
        Ok(())
    }

    /// Verifica se há cadeia opcional ativa e registra o salto de curto-circuito.
    pub fn optional_check(&mut self) -> CResult<()> {
        let Some(frame) = self.chain_patches.last_mut() else {
            return Err(CompileError::new(
                "encadeamento opcional fora de ChainExpression",
            ));
        };
        let jump = self.builder.emit_jump(Op::JumpIfNullish);
        frame.push(jump);
        Ok(())
    }

    fn compile_chain(&mut self, chain: &'b ChainExpression<'a>) -> CResult<()> {
        self.chain_patches.push(Vec::new());
        let result = match &chain.expression {
            ChainElement::CallExpression(call) => self.compile_call(call, false),
            ChainElement::StaticMemberExpression(member) => self.compile_get_static(member),
            ChainElement::ComputedMemberExpression(member) => self.compile_get_computed(member),
            ChainElement::PrivateFieldExpression(member) => self.compile_get_private(member),
            ChainElement::TSNonNullExpression(node) => self.compile_expr(&node.expression),
        };
        result?;
        let jumps = self.chain_patches.pop().unwrap_or_default();
        let jump_done = self.emit_jump_at(Op::Jump);
        let nullish = self.here();
        for jump in jumps {
            self.patch(jump, nullish);
        }
        self.emit_at(Op::LoadUndefined, &[]);
        self.patch_here(jump_done);
        Ok(())
    }

    fn compile_get_static(&mut self, member: &'b StaticMemberExpression<'a>) -> CResult<()> {
        if matches!(member.object, Expression::Super(_)) {
            let key = self.name(member.property.name.as_str());
            let fb = u32::from(self.builder.alloc_feedback());
            self.emit_at(Op::GetSuperProp, &[key, fb]);
            return Ok(());
        }
        self.compile_expr(&member.object)?;
        if member.optional {
            self.optional_check()?;
        }
        let obj = self.store_acc();
        let key = if member.property.name.as_str() == "length" {
            self.name("length")
        } else {
            self.name(member.property.name.as_str())
        };
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
        self.builder.free_reg(obj);
        Ok(())
    }

    fn compile_get_computed(&mut self, member: &'b ComputedMemberExpression<'a>) -> CResult<()> {
        if matches!(member.object, Expression::Super(_)) {
            let key = self.eval_to_reg(&member.expression)?;
            let fb = u32::from(self.builder.alloc_feedback());
            self.emit_at(Op::GetSuperElem, &[u32::from(key), fb]);
            self.builder.free_reg(key);
            return Ok(());
        }
        self.compile_expr(&member.object)?;
        if member.optional {
            self.optional_check()?;
        }
        let obj = self.store_acc();
        self.compile_expr(&member.expression)?;
        let key = self.store_acc();
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::GetElem, &[u32::from(obj), u32::from(key), fb]);
        self.builder.free_reg(key);
        self.builder.free_reg(obj);
        Ok(())
    }

    fn compile_get_private(&mut self, member: &'b PrivateFieldExpression<'a>) -> CResult<()> {
        self.compile_expr(&member.object)?;
        if member.optional {
            self.optional_check()?;
        }
        let obj = self.store_acc();
        let mangled = format!("\u{0}#{}", member.field.name.as_str());
        let key = self.name(&mangled);
        let fb = u32::from(self.builder.alloc_feedback());
        self.emit_at(Op::GetProp, &[u32::from(obj), key, fb]);
        self.builder.free_reg(obj);
        Ok(())
    }
}
