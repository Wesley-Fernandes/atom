//! Estado do compilador: montador, escopos léxicos, alvos de controle,
//! tabela de exceções e finalizadores pendentes.

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use atom_bytecode::{BytecodeBuilder, ExceptionEntry, Op};
use atom_parser::BindingId;
use oxc_ast::ast::{BlockStatement, PropertyKey};
use oxc_span::{GetSpan, Span};

use crate::scope_info::{LocalReg, ScopeContext};

/// Erro de compilação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    /// Mensagem legível.
    pub message: String,
}

impl CompileError {
    /// Cria um erro com a mensagem dada.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CompileError {}

/// Resultado de compilação.
pub type CResult<T> = Result<T, CompileError>;

/// Índice de linhas do texto-fonte para converter offsets em linha/coluna.
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    /// Constrói o índice a partir do texto UTF-8.
    pub fn new(source: &str) -> Self {
        let mut starts = vec![0usize];
        let bytes = source.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\r' => {
                    if bytes.get(index + 1) == Some(&b'\n') {
                        index += 1;
                    }
                    starts.push(index + 1);
                }
                b'\n' => starts.push(index + 1),
                _ => {}
            }
            index += 1;
        }
        Self { starts }
    }

    /// Linha e coluna (1-based, coluna em unidades UTF-16) do offset em bytes.
    pub fn line_col(&self, source: &str, offset: usize) -> (u32, u32) {
        let offset = offset.min(source.len());
        let line_index = self.starts.partition_point(|start| *start <= offset);
        let line_index = line_index.saturating_sub(1);
        let line_start = self.starts.get(line_index).copied().unwrap_or(0);
        let text = source.get(line_start..offset).unwrap_or("");
        let column = text.chars().map(char::len_utf16).sum::<usize>() + 1;
        ((line_index + 1) as u32, column as u32)
    }
}

/// Finalizador de `try/finally` ativo: bloco AST, id do `try` e profundidade.
#[derive(Clone, Copy)]
pub struct FinallyEntry<'b, 'a> {
    pub block: &'b BlockStatement<'a>,
    pub try_id: u32,
    pub env_depth: u16,
}

/// Contexto de um `try` ativo (usado para excluir os finalizadores inline da
/// própria faixa de exceção).
#[derive(Clone, Copy)]
pub struct TryCtx {
    pub id: u32,
}

/// Faixa de exceção bruta, ainda com buracos de código inline.
pub struct RawException {
    pub id: u32,
    pub start: u32,
    pub end: u32,
    pub handler: u32,
    pub env_depth: u16,
    pub holes: Vec<(u32, u32)>,
}

/// Alvo de `break`/`continue`.
pub struct ControlCtx {
    pub label: Option<String>,
    pub break_patches: Vec<usize>,
    pub continue_patches: Vec<usize>,
    pub break_depth: u16,
    pub continue_depth: u16,
    pub is_loop: bool,
}

/// Compilador de uma função (ou script/módulo).
pub struct Compiler<'b, 'a> {
    pub builder: BytecodeBuilder,
    pub lines: LineIndex,
    pub source: &'a str,
    pub strict: bool,
    pub depth: u16,
    pub try_stack: Vec<TryCtx>,
    pub raw_exceptions: Vec<RawException>,
    pub finally_stack: Vec<FinallyEntry<'b, 'a>>,
    pub controls: Vec<ControlCtx>,
    pub chain_patches: Vec<Vec<usize>>,
    pub is_module: bool,
    pub in_generator: bool,
    pub lower_await: bool,
    pub in_function: bool,
    pub module_exports: Option<u16>,
    pub scope_ctx: Option<Rc<ScopeContext>>,
    pub locals: HashMap<BindingId, LocalReg>,
    pub unit_scope: Option<atom_parser::ScopeId>,
    pub unit_has_env: bool,
    pub unit_uses_arguments: bool,
    /// Ligação do nome de expressão de função nomeada (fica pelo caminho por
    /// nome; nunca usa slot/registrador).
    pub slot_excluded: Option<BindingId>,
    pub unit_env_key: u16,
    pub unit_env_slots: u16,
    next_try_id: u32,
}

impl<'b, 'a> Compiler<'b, 'a> {
    /// Cria um compilador de função.
    pub fn new(name: &str, source: &'a str, strict: bool) -> Self {
        Self {
            builder: BytecodeBuilder::new(name),
            lines: LineIndex::new(source),
            source,
            strict,
            depth: 1,
            try_stack: Vec::new(),
            raw_exceptions: Vec::new(),
            finally_stack: Vec::new(),
            controls: Vec::new(),
            chain_patches: Vec::new(),
            is_module: false,
            in_generator: false,
            lower_await: false,
            in_function: false,
            module_exports: None,
            scope_ctx: None,
            locals: HashMap::new(),
            unit_scope: None,
            unit_has_env: true,
            unit_uses_arguments: true,
            slot_excluded: None,
            unit_env_key: 0,
            unit_env_slots: 0,
            next_try_id: 0,
        }
    }

    /// Marca a posição de origem das próximas instruções.
    pub fn mark(&mut self, span: Span) {
        let (line, column) = self.lines.line_col(self.source, span.start as usize);
        self.builder.mark(line, column);
    }

    /// Emite uma instrução sem atualizar a posição de origem.
    pub fn emit_at(&mut self, op: Op, args: &[u32]) -> usize {
        self.builder.emit(op, args)
    }

    /// Pc atual.
    pub fn here(&self) -> usize {
        self.builder.here()
    }

    /// Emite salto para destino a ser corrigido depois; devolve o offset do
    /// campo de destino.
    pub fn emit_jump(&mut self, span: Span, op: Op) -> usize {
        self.mark(span);
        self.builder.emit_jump(op)
    }

    /// Emite um salto sem posi��o de origem e devolve o offset do campo de
    /// destino.
    pub fn emit_jump_at(&mut self, op: Op) -> usize {
        self.emit_at(op, &[0]) + 1
    }

    /// Emite `IteratorNext` e devolve o offset do operando de salto.
    pub fn emit_iter_next(&mut self, iter: u16, value: u16) -> usize {
        self.emit_at(Op::IteratorNext, &[u32::from(iter), u32::from(value), 0]) + 5
    }

    /// Corrige um salto previamente emitido.
    pub fn patch(&mut self, operand_offset: usize, target: usize) {
        self.builder.patch_jump(operand_offset, target);
    }

    /// Corrige um salto para o pc atual.
    pub fn patch_here(&mut self, operand_offset: usize) {
        let target = self.here();
        self.patch(operand_offset, target);
    }

    /// Índice de constante string para um nome.
    pub fn name(&mut self, text: &str) -> u32 {
        self.builder.string_constant(text)
    }

    /// Índice de constante de chave estática a partir de uma `PropertyKey`.
    pub fn key_index(&mut self, key: &PropertyKey<'a>) -> CResult<u32> {
        use PropertyKey::*;
        match key {
            StaticIdentifier(name) => Ok(self.builder.string_constant(name.name.as_str())),
            PrivateIdentifier(name) => {
                let mangled = format!("\u{0}#{}", name.name.as_str());
                Ok(self.builder.string_constant(&mangled))
            }
            StringLiteral(literal) => Ok(self
                .builder
                .units_constant(&literal.value.as_str().encode_utf16().collect::<Vec<_>>())),
            NumericLiteral(literal) => {
                let text = number_to_string(literal.value);
                Ok(self.builder.string_constant(&text))
            }
            BooleanLiteral(literal) => {
                let text = if literal.value { "true" } else { "false" };
                Ok(self.builder.string_constant(text))
            }
            NullLiteral(_) => Ok(self.builder.string_constant("null")),
            _ => Err(CompileError::new(
                "chave de propriedade não estática não suportada aqui",
            )),
        }
    }

    /// Registra o início de um `try` e devolve o índice em `raw_exceptions`.
    pub fn open_exception(&mut self) -> (usize, u32) {
        let id = self.next_try_id;
        self.next_try_id += 1;
        let start = u32::try_from(self.here()).unwrap_or(u32::MAX);
        self.raw_exceptions.push(RawException {
            id,
            start,
            end: start,
            handler: start,
            env_depth: self.depth,
            holes: Vec::new(),
        });
        (self.raw_exceptions.len() - 1, id)
    }

    /// Fecha a faixa de exceção em `index` no pc atual.
    pub fn close_exception(&mut self, index: usize) {
        let end = u32::try_from(self.here()).unwrap_or(u32::MAX);
        self.raw_exceptions[index].end = end;
    }

    /// Define o destino do tratamento.
    pub fn set_handler(&mut self, index: usize, handler: usize) {
        self.raw_exceptions[index].handler = u32::try_from(handler).unwrap_or(u32::MAX);
    }

    /// Materializa a tabela de exceções expandindo os buracos.
    pub fn seal_exceptions(&self) -> Vec<ExceptionEntry> {
        let mut entries = Vec::new();
        for raw in &self.raw_exceptions {
            let mut segments = vec![(raw.start, raw.end)];
            for &(hole_start, hole_end) in &raw.holes {
                let mut next = Vec::new();
                for (start, end) in segments {
                    if hole_end <= start || hole_start >= end {
                        next.push((start, end));
                    } else {
                        if start < hole_start {
                            next.push((start, hole_start));
                        }
                        if hole_end < end {
                            next.push((hole_end, end));
                        }
                    }
                }
                segments = next;
            }
            for (start, end) in segments {
                if start < end {
                    entries.push(ExceptionEntry {
                        start,
                        end,
                        handler: raw.handler,
                        env_depth: raw.env_depth,
                    });
                }
            }
        }
        entries.sort_by_key(|entry| (entry.start, entry.end));
        entries
    }

    /// Emite `PopScope` até atingir a profundidade dada.
    pub fn pops_to(&mut self, depth: u16) {
        for _ in depth..self.depth {
            self.emit_at(Op::PopScope, &[]);
        }
    }

    /// Adiciona buracos de código de finalizador inline às faixas de exceção
    /// ativas desde o `try` indicado até o mais interno.
    fn add_inline_holes(&mut self, try_id: u32, start: u32, end: u32) {
        let Some(position) = self.try_stack.iter().position(|ctx| ctx.id == try_id) else {
            return;
        };
        let ids: Vec<u32> = self.try_stack[position..]
            .iter()
            .map(|ctx| ctx.id)
            .collect();
        for raw in &mut self.raw_exceptions {
            if ids.contains(&raw.id) {
                raw.holes.push((start, end));
            }
        }
    }

    /// Executa as cópias inline dos finalizadores cuja profundidade seja maior
    /// ou igual a `target_depth`, do mais interno para o mais externo.
    pub fn emit_finallys(&mut self, target_depth: u16) -> CResult<()> {
        let original: Vec<FinallyEntry<'b, 'a>> = self.finally_stack.clone();
        let mut index = original.len();
        while index > 0 {
            index -= 1;
            let entry = original[index];
            if entry.env_depth < target_depth {
                continue;
            }
            self.finally_stack = original[..index].to_vec();
            self.pops_to(entry.env_depth);
            let start = u32::try_from(self.here()).unwrap_or(u32::MAX);
            self.compile_block(entry.block)?;
            let end = u32::try_from(self.here()).unwrap_or(u32::MAX);
            self.add_inline_holes(entry.try_id, start, end);
        }
        self.finally_stack = original;
        Ok(())
    }

    /// Emite `break` (com ou sem rótulo).
    pub fn emit_break(&mut self, span: Span, label: Option<&str>) -> CResult<()> {
        let position = self
            .controls
            .iter()
            .rposition(|ctx| match label {
                Some(label) => ctx.label.as_deref() == Some(label),
                None => true,
            })
            .ok_or_else(|| CompileError::new("break fora de laço ou switch"))?;
        let depth = self.controls[position].break_depth;
        self.emit_finallys(depth)?;
        self.pops_to(depth);
        let jump = self.emit_jump(span, Op::Jump);
        self.controls[position].break_patches.push(jump);
        Ok(())
    }

    /// Emite `continue` (com ou sem rótulo).
    pub fn emit_continue(&mut self, span: Span, label: Option<&str>) -> CResult<()> {
        let position = self
            .controls
            .iter()
            .rposition(|ctx| {
                ctx.is_loop
                    && match label {
                        Some(label) => ctx.label.as_deref() == Some(label),
                        None => true,
                    }
            })
            .ok_or_else(|| CompileError::new("continue fora de laço"))?;
        let depth = self.controls[position].continue_depth;
        self.emit_finallys(depth)?;
        self.pops_to(depth);
        let jump = self.emit_jump(span, Op::Jump);
        self.controls[position].continue_patches.push(jump);
        Ok(())
    }
}

/// Converte um número em chave de propriedade textual (regra ECMAScript para
/// os casos comuns).
pub fn number_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    let text = format!("{value}");
    text
}

/// Coleta os nomes ligados por uma declaração exportada.
pub fn binding_names_of_declaration(
    declaration: &oxc_ast::ast::Declaration<'_>,
    out: &mut Vec<String>,
) {
    use oxc_ast::ast::Declaration::*;
    match declaration {
        VariableDeclaration(decl) => {
            for declarator in &decl.declarations {
                collect_binding_names(&declarator.id, out);
            }
        }
        FunctionDeclaration(func) => {
            if let Some(id) = &func.id {
                out.push(id.name.as_str().to_string());
            }
        }
        ClassDeclaration(class) => {
            if let Some(id) = &class.id {
                out.push(id.name.as_str().to_string());
            }
        }
        _ => {}
    }
}

/// Coleta os identificadores ligados por um padrão, com o span de cada um.
pub fn collect_binding_idents(
    pattern: &oxc_ast::ast::BindingPattern<'_>,
    out: &mut Vec<(String, Span)>,
) {
    use oxc_ast::ast::BindingPatternKind::*;
    match &pattern.kind {
        BindingIdentifier(id) => out.push((id.name.as_str().to_string(), id.span)),
        AssignmentPattern(assign) => collect_binding_idents(&assign.left, out),
        ObjectPattern(object) => {
            for property in &object.properties {
                collect_binding_idents(&property.value, out);
            }
            if let Some(rest) = &object.rest {
                collect_binding_idents(&rest.argument, out);
            }
        }
        ArrayPattern(array) => {
            for element in array.elements.iter().flatten() {
                collect_binding_idents(element, out);
            }
            if let Some(rest) = &array.rest {
                collect_binding_idents(&rest.argument, out);
            }
        }
    }
}

/// Coleta os identificadores ligados por um padrão de ligação.
pub fn collect_binding_names(pattern: &oxc_ast::ast::BindingPattern<'_>, out: &mut Vec<String>) {
    use oxc_ast::ast::BindingPatternKind::*;
    match &pattern.kind {
        BindingIdentifier(id) => out.push(id.name.as_str().to_string()),
        AssignmentPattern(assign) => collect_binding_names(&assign.left, out),
        ObjectPattern(object) => {
            for property in &object.properties {
                collect_binding_names(&property.value, out);
            }
            if let Some(rest) = &object.rest {
                collect_binding_names(&rest.argument, out);
            }
        }
        ArrayPattern(array) => {
            for element in array.elements.iter().flatten() {
                collect_binding_names(element, out);
            }
            if let Some(rest) = &array.rest {
                collect_binding_names(&rest.argument, out);
            }
        }
    }
}

/// Span de uma expressão/instrução genérica.
pub fn span_of<T: GetSpan>(node: &T) -> Span {
    node.span()
}
