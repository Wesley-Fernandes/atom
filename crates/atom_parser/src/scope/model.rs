use std::fmt;

use oxc_span::Span;

/// Identificador de um escopo dentro de [`ScopeAnalysis`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopeId(usize);

impl ScopeId {
    pub(super) fn from_index(index: usize) -> Self {
        Self(index)
    }

    pub(super) fn index(self) -> usize {
        self.0
    }
}

/// Identificador de uma ligação (variável, parâmetro, função, classe ou import).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BindingId(usize);

impl BindingId {
    pub(super) fn from_index(index: usize) -> Self {
        Self(index)
    }

    pub(super) fn index(self) -> usize {
        self.0
    }
}

/// Tipo de escopo léxico.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Program,
    Function,
    Arrow,
    Block,
    Class,
    Catch,
    ClassStaticBlock,
    Other,
}

impl fmt::Display for ScopeKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Program => "program",
            Self::Function => "function",
            Self::Arrow => "arrow",
            Self::Block => "block",
            Self::Class => "class",
            Self::Catch => "catch",
            Self::ClassStaticBlock => "class-static-block",
            Self::Other => "other",
        };
        formatter.write_str(name)
    }
}

/// Um escopo léxico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub id: ScopeId,
    pub parent: Option<ScopeId>,
    pub kind: ScopeKind,
    /// Span do nó AST que criou o escopo, em bytes UTF-8.
    pub span: Span,
    pub strict: bool,
    /// Ligações declaradas diretamente neste escopo, em ordem de declaração.
    pub bindings: Vec<BindingId>,
}

/// Como uma ligação foi declarada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingKind {
    Var,
    Let,
    Const,
    Using,
    AwaitUsing,
    Function,
    Class,
    Parameter,
    CatchParameter,
    Import,
    Other,
}

impl fmt::Display for BindingKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Var => "var",
            Self::Let => "let",
            Self::Const => "const",
            Self::Using => "using",
            Self::AwaitUsing => "await-using",
            Self::Function => "function",
            Self::Class => "class",
            Self::Parameter => "parameter",
            Self::CatchParameter => "catch-parameter",
            Self::Import => "import",
            Self::Other => "other",
        };
        formatter.write_str(name)
    }
}

/// Uma ligação declarada no programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub id: BindingId,
    pub name: String,
    pub kind: BindingKind,
    pub scope: ScopeId,
    /// Span do identificador que declara a ligação, em bytes UTF-8.
    pub span: Span,
    /// Spans de todas as declarações que compartilham esta ligação (por
    /// exemplo, parâmetro e `var` com o mesmo nome).
    pub declarations: Vec<Span>,
    /// `true` se alguma referência de valor parte de outra função (closure).
    pub captured: bool,
    /// `true` se a ligação começa não inicializada e exige checagem de TDZ.
    pub tdz: bool,
}

/// Uma referência a uma ligação local ou a um nome global/não resolvido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// Span do identificador referenciado, em bytes UTF-8.
    pub span: Span,
    pub name: String,
    /// Escopo onde a referência aparece.
    pub scope: ScopeId,
    /// `None` para nomes não resolvidos (globais ou inexistentes).
    pub binding: Option<BindingId>,
    pub read: bool,
    pub write: bool,
    /// Referência exclusiva de tipo (TypeScript); não existe em tempo de execução.
    pub type_only: bool,
}

/// Resultado da análise de escopo de um programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeAnalysis {
    /// Escopos em ordem de criação (programa primeiro), com o pai antes dos filhos.
    pub scopes: Vec<Scope>,
    pub bindings: Vec<Binding>,
    /// Referências em ordem de posição no texto-fonte.
    pub references: Vec<Reference>,
}

impl ScopeAnalysis {
    /// Devolve a ligação pelo identificador.
    ///
    /// # Panics
    ///
    /// Entra em panic se `id` não pertence a esta análise.
    pub fn binding(&self, id: BindingId) -> &Binding {
        &self.bindings[id.index()]
    }

    /// Devolve o escopo pelo identificador.
    ///
    /// # Panics
    ///
    /// Entra em panic se `id` não pertence a esta análise.
    pub fn scope(&self, id: ScopeId) -> &Scope {
        &self.scopes[id.index()]
    }
}

impl fmt::Display for ScopeAnalysis {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "scopes:")?;
        for scope in &self.scopes {
            write!(formatter, "  #{} {} parent=", scope.id.index(), scope.kind)?;
            match scope.parent {
                Some(parent) => write!(formatter, "#{}", parent.index())?,
                None => formatter.write_str("-")?,
            }
            write!(formatter, " span=")?;
            write_span(formatter, scope.span)?;
            writeln!(formatter, " strict={}", scope.strict)?;
            if !scope.bindings.is_empty() {
                formatter.write_str("    bindings:")?;
                for binding_id in &scope.bindings {
                    write!(formatter, " #{}", binding_id.index())?;
                }
                formatter.write_str("\n")?;
            }
        }
        writeln!(formatter, "bindings:")?;
        for binding in &self.bindings {
            write!(
                formatter,
                "  #{} {} {} scope=#{} span=",
                binding.id.index(),
                binding.name,
                binding.kind,
                binding.scope.index()
            )?;
            write_span(formatter, binding.span)?;
            writeln!(
                formatter,
                " captured={} tdz={}",
                binding.captured, binding.tdz
            )?;
        }
        writeln!(formatter, "references:")?;
        for reference in &self.references {
            formatter.write_str("  ")?;
            write_span(formatter, reference.span)?;
            write!(
                formatter,
                " {} scope=#{} -> ",
                reference.name,
                reference.scope.index()
            )?;
            match reference.binding {
                Some(binding_id) => {
                    let binding = &self.bindings[binding_id.index()];
                    write!(formatter, "#{} ({})", binding_id.index(), binding.name)?;
                }
                None => formatter.write_str("global")?,
            }
            let access = match (reference.read, reference.write) {
                (true, true) => "read_write",
                (true, false) => "read",
                (false, true) => "write",
                (false, false) => "none",
            };
            write!(formatter, " {access}")?;
            if reference.type_only {
                formatter.write_str(" type")?;
            }
            formatter.write_str("\n")?;
        }
        Ok(())
    }
}

fn write_span(formatter: &mut fmt::Formatter<'_>, span: Span) -> fmt::Result {
    write!(formatter, "[{}..{}]", span.start, span.end)
}
