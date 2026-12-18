//! Análise de escopo da FE-02 sobre `oxc_semantic`.
//!
//! O resultado é próprio do ATOM: escopos, ligações e referências são copiados
//! para estruturas sem empréstimos da AST. O compilador usa `captured` para
//! decidir entre slot de frame e célula de closure e `tdz` para inicializar o
//! slot como não inicializado e checar leituras antes da inicialização.

mod analysis;
mod model;

pub use analysis::analyze_scopes;
pub use model::{
    Binding, BindingId, BindingKind, Reference, Scope, ScopeAnalysis, ScopeId, ScopeKind,
};
