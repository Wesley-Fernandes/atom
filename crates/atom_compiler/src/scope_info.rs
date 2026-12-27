//! Resolução de ligações locais para registradores (Fase A.1).
//!
//! Usa a análise de escopos do `atom_parser` (`ScopeAnalysis`) para ligar cada
//! referência/declaração à sua `BindingId`. Ligações locais não capturadas
//! (parâmetros, `var`, `let`, `const` e parâmetro de `catch`, fora de unidades
//! com `eval`/`with`) ganham um registrador fixo do frame; o que é capturado,
//! global ou dinâmico continua pelo caminho de ambiente por nome.

use std::collections::{HashMap, VecDeque};

use atom_bytecode::Op;
use atom_parser::{Binding, BindingId, BindingKind, ScopeAnalysis, ScopeId, ScopeKind};
use oxc_span::Span;

use crate::context::Compiler;

/// Modo do escopo raiz da unidade compilada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgramMode {
    /// Script clássico: o topo fica no ambiente global (persiste entre
    /// avaliações no mesmo contexto); blocos internos podem usar registradores.
    Script,
    /// Módulo ES: o topo fica no ambiente do módulo; blocos internos podem.
    Module,
    /// Corpo de função/arrow/método.
    Function,
}

/// Ligação local alocada em um registrador do frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalReg {
    pub(crate) reg: u16,
    pub(crate) tdz: bool,
    pub(crate) mutable: bool,
    /// Ligação no escopo raiz da unidade (função/script): mantém o
    /// `DeclareLet`/`DeclareConst` no ambiente por compatibilidade.
    pub(crate) root_scope: bool,
    /// `var`: começa como `undefined` no início da função.
    pub(crate) init_undefined: bool,
}

/// Ligação em slot indexado de um registro de ambiente (A.2).
#[derive(Debug, Clone, Copy)]
pub(crate) struct EnvSlot {
    pub(crate) key: u16,
    pub(crate) slot: u16,
    pub(crate) mutable: bool,
}

/// Onde uma ligação local está guardada.
#[derive(Debug, Clone, Copy)]
pub(crate) enum BindingLoc {
    Reg(LocalReg),
    Slot(EnvSlot),
}

impl BindingLoc {
    pub(crate) fn is_mutable(self) -> bool {
        match self {
            Self::Reg(local) => local.mutable,
            Self::Slot(slot) => slot.mutable,
        }
    }
}

/// Contexto de escopos compartilhado entre o compilador raiz e as funções
/// aninhadas.
pub(crate) struct ScopeContext {
    analysis: ScopeAnalysis,
    ref_bindings: HashMap<(u32, u32), BindingId>,
    decl_bindings: HashMap<(u32, u32), BindingId>,
    children: Vec<Vec<ScopeId>>,
    scopes_by_span: HashMap<(u32, u32), Vec<ScopeId>>,
    program_scope: Option<ScopeId>,
    /// Chave (1-based) e tabela de slots indexados por escopo (A.2).
    keys: Vec<u16>,
    slot_counts: Vec<u16>,
    slots: HashMap<BindingId, EnvSlot>,
    /// `true` quando a unidade contém referência a `eval` ou `with`, o que
    /// torna o ambiente dinâmico (tudo fica no caminho por nome).
    pub(crate) dynamic: bool,
}

fn span_key(span: Span) -> (u32, u32) {
    (span.start, span.end)
}

/// Detecta a palavra-chave `with` fora de identificadores (conservador:
/// qualquer ocorrência isolada da palavra desliga a otimização).
fn contains_keyword(source: &str, word: &str) -> bool {
    let mut start = None;
    for (index, ch) in source.char_indices() {
        let is_ident = ch.is_alphanumeric() || ch == '_' || ch == '$';
        if is_ident {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(begin) = start.take() {
            if &source[begin..index] == word {
                return true;
            }
        }
    }
    if let Some(begin) = start
        && &source[begin..] == word
    {
        return true;
    }
    false
}

impl ScopeContext {
    pub(crate) fn new(analysis: ScopeAnalysis, source: &str) -> Self {
        let mut ref_bindings = HashMap::new();
        for reference in &analysis.references {
            if reference.type_only {
                continue;
            }
            if let Some(binding) = reference.binding {
                ref_bindings
                    .entry(span_key(reference.span))
                    .or_insert(binding);
            }
        }
        let mut decl_bindings = HashMap::new();
        for binding in &analysis.bindings {
            decl_bindings
                .entry(span_key(binding.span))
                .or_insert(binding.id);
        }
        let mut children = vec![Vec::new(); analysis.scopes.len()];
        let mut scopes_by_span: HashMap<(u32, u32), Vec<ScopeId>> = HashMap::new();
        for scope in &analysis.scopes {
            scopes_by_span
                .entry(span_key(scope.span))
                .or_default()
                .push(scope.id);
            if let Some(parent) = scope.parent {
                let parent_index = analysis
                    .scopes
                    .iter()
                    .position(|candidate| candidate.id == parent);
                if let Some(parent_index) = parent_index {
                    children[parent_index].push(scope.id);
                }
            }
        }
        let program_scope = analysis
            .scopes
            .iter()
            .find(|scope| scope.kind == ScopeKind::Program)
            .map(|scope| scope.id);
        let dynamic = analysis
            .references
            .iter()
            .any(|reference| !reference.type_only && reference.name == "eval")
            || contains_keyword(source, "with");

        // A.2: atribui chave de escopo e slots indexados para ligações que
        // serão resolvidas pelo ambiente (não capturadas em registro, ou
        // capturadas). Program/Class/ClassStaticBlock e unidades dinâmicas
        // continuam pelo caminho por nome.
        let mut keys = vec![0u16; analysis.scopes.len()];
        let mut slot_counts = vec![0u16; analysis.scopes.len()];
        let mut slots = HashMap::new();
        if !dynamic {
            for (index, scope) in analysis.scopes.iter().enumerate() {
                if index + 1 > usize::from(u16::MAX) {
                    break;
                }
                if !matches!(
                    scope.kind,
                    ScopeKind::Function | ScopeKind::Arrow | ScopeKind::Block | ScopeKind::Catch
                ) {
                    continue;
                }
                let key = (index + 1) as u16;
                let mut count: u16 = 0;
                let mut assigned = Vec::new();
                for &binding_id in &scope.bindings {
                    let binding = analysis.binding(binding_id);
                    if binding.name == "arguments" {
                        continue;
                    }
                    if !matches!(
                        binding.kind,
                        BindingKind::Parameter
                            | BindingKind::Var
                            | BindingKind::Let
                            | BindingKind::Const
                            | BindingKind::Function
                            | BindingKind::Class
                    ) {
                        continue;
                    }
                    if count == u16::MAX {
                        break;
                    }
                    assigned.push((
                        binding_id,
                        EnvSlot {
                            key,
                            slot: count,
                            mutable: binding.kind != BindingKind::Const,
                        },
                    ));
                    count += 1;
                }
                if count > 0 {
                    keys[index] = key;
                    slot_counts[index] = count;
                    for (binding_id, slot) in assigned {
                        slots.insert(binding_id, slot);
                    }
                }
            }
        }
        Self {
            analysis,
            ref_bindings,
            decl_bindings,
            children,
            scopes_by_span,
            program_scope,
            keys,
            slot_counts,
            slots,
            dynamic,
        }
    }

    pub(crate) fn program_scope(&self) -> Option<ScopeId> {
        self.program_scope
    }

    pub(crate) fn binding(&self, id: BindingId) -> &Binding {
        self.analysis.binding(id)
    }

    pub(crate) fn scope(&self, id: ScopeId) -> &atom_parser::Scope {
        self.analysis.scope(id)
    }

    fn scope_index(&self, id: ScopeId) -> Option<usize> {
        self.analysis
            .scopes
            .iter()
            .position(|scope| scope.id == id)
    }

    pub(crate) fn children_of(&self, id: ScopeId) -> &[ScopeId] {
        self.scope_index(id)
            .and_then(|index| self.children.get(index))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Escopo de função/arrow cujo span é exatamente `span`.
    pub(crate) fn function_scope_at(&self, span: Span) -> Option<ScopeId> {
        self.scopes_by_span.get(&span_key(span))?.iter().copied().find(
            |id| {
                matches!(
                    self.scope(*id).kind,
                    ScopeKind::Function | ScopeKind::Arrow
                )
            },
        )
    }

    /// Escopo de bloco/laço/switch cujo span é exatamente `span`.
    pub(crate) fn block_scope_at(&self, span: Span) -> Option<ScopeId> {
        self.scopes_by_span.get(&span_key(span))?.iter().copied().find(
            |id| {
                !matches!(
                    self.scope(*id).kind,
                    ScopeKind::Function
                        | ScopeKind::Arrow
                        | ScopeKind::Program
                        | ScopeKind::Class
                        | ScopeKind::ClassStaticBlock
                )
            },
        )
    }

    pub(crate) fn binding_of_ref(&self, span: Span) -> Option<BindingId> {
        self.ref_bindings.get(&span_key(span)).copied()
    }

    pub(crate) fn binding_of_decl(&self, span: Span) -> Option<BindingId> {
        self.decl_bindings.get(&span_key(span)).copied()
    }

    pub(crate) fn slot_of_binding(&self, id: BindingId) -> Option<EnvSlot> {
        self.slots.get(&id).copied()
    }

    pub(crate) fn scope_key(&self, id: ScopeId) -> u16 {
        self.scope_index(id)
            .and_then(|index| self.keys.get(index).copied())
            .unwrap_or(0)
    }

    pub(crate) fn scope_slot_count(&self, id: ScopeId) -> u16 {
        self.scope_index(id)
            .and_then(|index| self.slot_counts.get(index).copied())
            .unwrap_or(0)
    }

    pub(crate) fn binding_in_scope_by_name(
        &self,
        scope: ScopeId,
        name: &str,
    ) -> Option<BindingId> {
        self.scope(scope)
            .bindings
            .iter()
            .copied()
            .find(|id| self.binding(*id).name == name)
    }

    /// `true` se há referência de valor ao nome dentro do span dado (inclui
    /// funções aninhadas; conservador).
    pub(crate) fn has_named_ref_in_span(&self, span: Span, name: &str) -> bool {
        self.analysis.references.iter().any(|reference| {
            !reference.type_only
                && reference.name == name
                && reference.span.start >= span.start
                && reference.span.end <= span.end
        })
    }
}

impl<'b, 'a> Compiler<'b, 'a> {
    fn local_of_binding(&self, id: Option<BindingId>) -> Option<LocalReg> {
        let id = id?;
        self.locals.get(&id).copied()
    }

    fn slot_of_binding_checked(&self, id: Option<BindingId>) -> Option<EnvSlot> {
        let id = id?;
        if self.slot_excluded == Some(id) {
            return None;
        }
        self.scope_ctx.as_ref()?.slot_of_binding(id)
    }

    pub(crate) fn local_of_ref(&self, span: Span) -> Option<LocalReg> {
        let ctx = self.scope_ctx.as_ref()?;
        self.local_of_binding(ctx.binding_of_ref(span))
    }

    pub(crate) fn local_of_decl(&self, span: Span) -> Option<LocalReg> {
        let ctx = self.scope_ctx.as_ref()?;
        self.local_of_binding(ctx.binding_of_decl(span))
    }

    pub(crate) fn slot_of_ref(&self, span: Span) -> Option<EnvSlot> {
        let ctx = self.scope_ctx.as_ref()?;
        self.slot_of_binding_checked(ctx.binding_of_ref(span))
    }

    pub(crate) fn slot_of_decl(&self, span: Span) -> Option<EnvSlot> {
        let ctx = self.scope_ctx.as_ref()?;
        self.slot_of_binding_checked(ctx.binding_of_decl(span))
    }

    /// Localização (registrador ou slot indexado) de uma referência.
    pub(crate) fn binding_ref_loc(&self, span: Span) -> Option<BindingLoc> {
        if let Some(local) = self.local_of_ref(span) {
            return Some(BindingLoc::Reg(local));
        }
        self.slot_of_ref(span).map(BindingLoc::Slot)
    }

    /// Localização (registrador ou slot indexado) de uma declaração.
    pub(crate) fn binding_decl_loc(&self, span: Span) -> Option<BindingLoc> {
        if let Some(local) = self.local_of_decl(span) {
            return Some(BindingLoc::Reg(local));
        }
        self.slot_of_decl(span).map(BindingLoc::Slot)
    }

    /// Localização (registrador ou slot) de uma ligação pelo nome no escopo
    /// raiz da unidade (usada no prólogo para `var`/funções/parâmetros).
    pub(crate) fn binding_in_unit_loc(&self, name: &str) -> Option<BindingLoc> {
        let ctx = self.scope_ctx.as_ref()?;
        let scope = self.unit_scope?;
        let id = ctx.binding_in_scope_by_name(scope, name)?;
        if let Some(local) = self.locals.get(&id) {
            return Some(BindingLoc::Reg(*local));
        }
        if self.slot_excluded == Some(id) {
            return None;
        }
        ctx.slot_of_binding(id).map(BindingLoc::Slot)
    }

    /// Aloca registradores para as ligações elegíveis da unidade a partir de
    /// `scope`, sem entrar em funções/arrows/blocos estáticos aninhados.
    pub(crate) fn prepare_locals(&mut self, scope: ScopeId, mode: ProgramMode) {
        let Some(ctx) = self.scope_ctx.clone() else {
            return;
        };
        if ctx.dynamic {
            return;
        }
        let mut queue: VecDeque<ScopeId> = VecDeque::new();
        queue.push_back(scope);
        while let Some(sid) = queue.pop_front() {
            if sid != scope {
                let kind = ctx.scope(sid).kind;
                if matches!(
                    kind,
                    ScopeKind::Function | ScopeKind::Arrow | ScopeKind::ClassStaticBlock
                ) {
                    continue;
                }
            }
            for &binding_id in &ctx.scope(sid).bindings {
                let binding = ctx.binding(binding_id);
                if binding.captured || binding.name == "arguments" {
                    continue;
                }
                let allowed = if sid == scope {
                    match mode {
                        ProgramMode::Script | ProgramMode::Module => false,
                        ProgramMode::Function => matches!(
                            binding.kind,
                            BindingKind::Parameter
                                | BindingKind::Var
                                | BindingKind::Let
                                | BindingKind::Const
                                | BindingKind::CatchParameter
                        ),
                    }
                } else {
                    matches!(
                        binding.kind,
                        BindingKind::Parameter
                            | BindingKind::Var
                            | BindingKind::Let
                            | BindingKind::Const
                            | BindingKind::CatchParameter
                    )
                };
                if !allowed {
                    continue;
                }
                let reg = self.builder.alloc_reg();
                self.locals.insert(
                    binding_id,
                    LocalReg {
                        reg,
                        tdz: binding.tdz,
                        mutable: binding.kind != BindingKind::Const,
                        root_scope: sid == scope,
                        init_undefined: binding.kind == BindingKind::Var,
                    },
                );
            }
            for &child in ctx.children_of(sid) {
                queue.push_back(child);
            }
        }
    }

    /// Inicializa os registradores locais no início da unidade: TDZ para
    /// ligações com TDZ e `undefined` para `var`.
    pub(crate) fn emit_local_initializers(&mut self) {
        let mut entries: Vec<LocalReg> = self.locals.values().copied().collect();
        entries.sort_by_key(|local| local.reg);
        for local in entries {
            if local.tdz {
                self.emit_at(Op::LoadTdz, &[u32::from(local.reg)]);
            } else if local.init_undefined {
                self.emit_at(Op::LoadUndefined, &[]);
                self.emit_at(Op::StoreReg, &[u32::from(local.reg)]);
            }
        }
    }

    /// Configura o escopo raiz do script/módulo e prepara seus locais.
    pub(crate) fn setup_program_scope(&mut self, is_module: bool) {
        let Some(ctx) = self.scope_ctx.clone() else {
            self.unit_has_env = true;
            return;
        };
        let Some(scope) = ctx.program_scope() else {
            self.unit_has_env = true;
            return;
        };
        self.unit_scope = Some(scope);
        let mode = if is_module {
            ProgramMode::Module
        } else {
            ProgramMode::Script
        };
        self.prepare_locals(scope, mode);
        self.unit_has_env = true;
        self.unit_env_key = 0;
        self.unit_env_slots = 0;
    }

    /// Configura o escopo de uma função/arrow e prepara seus locais.
    pub(crate) fn attach_function_scope(&mut self, span: Span, is_arrow: bool) {
        let Some(ctx) = self.scope_ctx.clone() else {
            self.unit_has_env = true;
            self.unit_uses_arguments = !is_arrow;
            return;
        };
        if ctx.dynamic {
            self.unit_has_env = true;
            self.unit_uses_arguments = !is_arrow;
            return;
        }
        match ctx.function_scope_at(span) {
            Some(scope) => {
                self.unit_scope = Some(scope);
                self.prepare_locals(scope, ProgramMode::Function);
                let root_has_env = ctx
                    .scope(scope)
                    .bindings
                    .iter()
                    .any(|id| !self.locals.contains_key(id));
                let root_has_slot_env = ctx.scope(scope).bindings.iter().any(|&id| {
                    !self.locals.contains_key(&id)
                        && self.slot_of_binding_checked(Some(id)).is_some()
                });
                self.unit_uses_arguments =
                    !is_arrow && ctx.has_named_ref_in_span(span, "arguments");
                self.unit_has_env =
                    root_has_env || (self.unit_uses_arguments && !is_arrow);
                if root_has_slot_env {
                    self.unit_env_key = ctx.scope_key(scope);
                    self.unit_env_slots = ctx.scope_slot_count(scope);
                }
            }
            None => {
                self.unit_has_env = true;
                self.unit_uses_arguments = !is_arrow;
            }
        }
    }

    /// Emite a leitura de um identificador (registrador ou slot indexado);
    /// devolve `false` quando a ligação precisa do caminho por nome.
    pub(crate) fn emit_load_binding_ref(&mut self, span: Span, name: &str) -> bool {
        match self.binding_ref_loc(span) {
            Some(BindingLoc::Reg(local)) => {
                if local.tdz {
                    let index = self.name(name);
                    self.emit_at(Op::LoadRegTdz, &[u32::from(local.reg), index]);
                } else {
                    self.emit_at(Op::LoadReg, &[u32::from(local.reg)]);
                }
                true
            }
            Some(BindingLoc::Slot(slot)) => {
                let index = self.name(name);
                self.emit_at(
                    Op::LoadSlot,
                    &[u32::from(slot.key), u32::from(slot.slot), index],
                );
                true
            }
            None => false,
        }
    }

    pub(crate) fn emit_load_local_ref(&mut self, span: Span, name: &str) -> bool {
        self.emit_load_binding_ref(span, name)
    }

    /// Emite a atribuição do acumulador a uma ligação (registrador ou slot);
    /// para `const` emite `ThrowTypeError`.
    pub(crate) fn emit_assign_binding(&mut self, loc: BindingLoc, name: &str) {
        if !loc.is_mutable() {
            let message = format!("Assignment to constant variable '{name}'.");
            let index = self.builder.string_constant(&message);
            self.emit_at(Op::ThrowTypeError, &[index]);
            return;
        }
        match loc {
            BindingLoc::Reg(local) => {
                self.emit_at(Op::StoreReg, &[u32::from(local.reg)]);
            }
            BindingLoc::Slot(slot) => {
                let index = self.name(name);
                self.emit_at(
                    Op::StoreSlot,
                    &[u32::from(slot.key), u32::from(slot.slot), index],
                );
            }
        }
    }

    /// Emite a inicialização (`let`/`const`/`var`/parâmetro) numa ligação.
    pub(crate) fn emit_init_binding(&mut self, loc: BindingLoc) {
        match loc {
            BindingLoc::Reg(local) => {
                self.emit_at(Op::StoreReg, &[u32::from(local.reg)]);
            }
            BindingLoc::Slot(slot) => {
                self.emit_at(
                    Op::InitSlot,
                    &[u32::from(slot.key), u32::from(slot.slot)],
                );
            }
        }
    }

    /// Empilha o escopo de ambiente correspondente ao span (`PushScopeSlots`
    /// quando o escopo tem tabela de slots indexada).
    pub(crate) fn emit_scope_push_for_span(&mut self, span: Span) {
        if let Some(ctx) = self.scope_ctx.as_ref()
            && let Some(scope) = ctx.block_scope_at(span)
        {
            let key = ctx.scope_key(scope);
            let count = ctx.scope_slot_count(scope);
            if key != 0 && count > 0 {
                self.emit_at(Op::PushScopeSlots, &[u32::from(key), u32::from(count)]);
                return;
            }
        }
        self.emit_at(Op::PushScope, &[]);
    }

    /// Decide se o bloco com o span dado precisa de célula de ambiente.
    pub(crate) fn block_needs_env(&self, span: Span) -> bool {
        let Some(ctx) = self.scope_ctx.as_ref() else {
            return true;
        };
        if ctx.dynamic {
            return true;
        }
        match ctx.block_scope_at(span) {
            Some(scope) => ctx
                .scope(scope)
                .bindings
                .iter()
                .any(|id| !self.locals.contains_key(id)),
            None => true,
        }
    }

    /// Decide se o `for`/`switch` (`let`/`const` próprio) precisa de ambiente.
    pub(crate) fn span_scope_needs_env(&self, span: Span) -> bool {
        let Some(ctx) = self.scope_ctx.as_ref() else {
            return true;
        };
        if ctx.dynamic {
            return true;
        }
        match ctx.block_scope_at(span) {
            Some(scope) => ctx
                .scope(scope)
                .bindings
                .iter()
                .any(|id| !self.locals.contains_key(id)),
            None => true,
        }
    }

    /// Decide se o parâmetro de `catch` precisa de célula de ambiente.
    pub(crate) fn catch_param_needs_env(
        &self,
        param: Option<&'b oxc_ast::ast::BindingPattern<'a>>,
    ) -> bool {
        let Some(param) = param else {
            return false;
        };
        let Some(ctx) = self.scope_ctx.as_ref() else {
            return true;
        };
        if ctx.dynamic {
            return true;
        }
        let mut idents = Vec::new();
        crate::context::collect_binding_idents(param, &mut idents);
        idents
            .iter()
            .any(|(_, span)| self.local_of_decl(*span).is_none())
    }

    /// Aplica as flags de ambiente/argumentos/slots ao bytecode da função.
    pub(crate) fn apply_unit_flags(&mut self) {
        self.builder.has_env = self.unit_has_env;
        self.builder.uses_arguments = self.unit_uses_arguments;
        self.builder.env_key = self.unit_env_key;
        self.builder.env_slots = self.unit_env_slots;
    }
}
