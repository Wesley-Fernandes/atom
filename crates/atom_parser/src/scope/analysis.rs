use std::collections::HashMap;

use oxc_ast::AstKind;
use oxc_ast::ast::{BindingPatternKind, Program, VariableDeclarationKind};
use oxc_semantic::{
    AstNode, AstNodes, NodeId, ScopeFlags, ScopeId as OxcScopeId, Scoping, SemanticBuilder,
    SymbolId,
};
use oxc_span::{GetSpan, Span};

use super::model::{
    Binding, BindingId, BindingKind, Reference, Scope, ScopeAnalysis, ScopeId, ScopeKind,
};

/// Analisa escopos, ligações e referências de um programa já parseado.
///
/// A análise não aplica early errors; o chamador deve passar somente programas
/// que já passaram por [`crate::parse`], que os rejeita via `oxc_semantic`. A
/// AST precisa ter sido alocada na arena viva durante a chamada.
pub fn analyze_scopes(program: &Program<'_>) -> ScopeAnalysis {
    let semantic = SemanticBuilder::new().build(program).semantic;
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();

    let oxc_scopes: Vec<OxcScopeId> = scoping.scope_descendants_from_root().collect();
    let mut scope_ids: HashMap<OxcScopeId, ScopeId> = HashMap::with_capacity(oxc_scopes.len());
    for (index, oxc_scope) in oxc_scopes.iter().copied().enumerate() {
        scope_ids.insert(oxc_scope, ScopeId::from_index(index));
    }

    let mut scopes = Vec::with_capacity(oxc_scopes.len());
    for oxc_scope in oxc_scopes.iter().copied() {
        let id = scope_ids[&oxc_scope];
        let flags = scoping.scope_flags(oxc_scope);
        let parent = scoping
            .scope_parent_id(oxc_scope)
            .and_then(|parent| scope_ids.get(&parent).copied());
        let node_id = scoping.get_node_id(oxc_scope);
        let (span, kind) = if flags.is_top() {
            (program.span(), scope_kind(flags, None))
        } else {
            let node = nodes.get_node(node_id);
            (node.span(), scope_kind(flags, Some(node.kind())))
        };
        scopes.push(Scope {
            id,
            parent,
            kind,
            span,
            strict: flags.is_strict_mode(),
            bindings: Vec::new(),
        });
    }

    // Dono de cada escopo para captura: criação de função, arrow ou bloco
    // estático. O programa não é dono; filhos sem função herdam o dono.
    let mut owners: Vec<Owner> = Vec::with_capacity(scopes.len());
    for oxc_scope in oxc_scopes.iter().copied() {
        let id = scope_ids[&oxc_scope];
        let flags = scoping.scope_flags(oxc_scope);
        let is_owner = flags.is_function() || flags.is_arrow() || flags.is_class_static_block();
        let owner = if is_owner {
            Owner::Scope(id)
        } else {
            scopes[id.index()]
                .parent
                .map_or(Owner::Program, |parent| owners[parent.index()])
        };
        owners.push(owner);
    }

    let mut bindings = Vec::new();
    let mut binding_by_symbol: HashMap<SymbolId, BindingId> = HashMap::new();
    // Símbolos Annex B de função em `if` (sloppy) não pertencem a escopo algum
    // em `oxc_semantic`; resolvemos para o escopo var mais próximo e mantemos
    // uma busca por nome porque o `oxc` deixa as referências sem símbolo.
    let mut annex_b_bindings: HashMap<ScopeId, HashMap<String, BindingId>> = HashMap::new();
    for symbol_id in scoping.symbol_ids() {
        let symbol_scope = scoping.symbol_scope_id(symbol_id);
        let (scope, annex_b) = if let Some(&scope) = scope_ids.get(&symbol_scope) {
            (scope, false)
        } else if let Some(scope) = dangling_var_scope(scoping, nodes, symbol_id, &scope_ids) {
            (scope, true)
        } else {
            continue;
        };
        let id = BindingId::from_index(bindings.len());
        binding_by_symbol.insert(symbol_id, id);
        let declaration = scoping.symbol_declaration(symbol_id);
        let kind = binding_kind(nodes, declaration);
        let name = scoping.symbol_name(symbol_id).to_string();
        if annex_b {
            annex_b_bindings
                .entry(scope)
                .or_default()
                .insert(name.clone(), id);
        }
        let span = scoping.symbol_span(symbol_id);
        bindings.push(Binding {
            id,
            name,
            kind,
            scope,
            span,
            declarations: vec![span],
            captured: false,
            tdz: binding_requires_tdz(nodes, declaration, kind),
        });
    }

    // `var` redeclarando um parâmetro (ou outra declaração `var`) compartilha o
    // mesmo símbolo no oxc, mas cada `BindingIdentifier` tem seu próprio span.
    // Registra todos para que o compilador resolva a declaração para a mesma
    // ligação local em vez de cair no caminho por nome.
    for node in nodes.iter() {
        let AstKind::BindingIdentifier(identifier) = node.kind() else {
            continue;
        };
        let Some(symbol_id) = identifier.symbol_id.get() else {
            continue;
        };
        let Some(&binding_id) = binding_by_symbol.get(&symbol_id) else {
            continue;
        };
        let declarations = &mut bindings[binding_id.index()].declarations;
        if !declarations.contains(&identifier.span) {
            declarations.push(identifier.span);
        }
    }

    let mut references = Vec::new();
    for node in nodes.iter() {
        let AstKind::IdentifierReference(identifier) = node.kind() else {
            continue;
        };
        let Some(reference_id) = identifier.reference_id.get() else {
            continue;
        };
        let Some(&scope) = scope_ids.get(&node.scope_id()) else {
            continue;
        };
        let reference = scoping.get_reference(reference_id);
        let flags = reference.flags();
        let type_only = flags.is_type_only();
        let binding = reference
            .symbol_id()
            .and_then(|symbol_id| binding_by_symbol.get(&symbol_id).copied())
            .or_else(|| {
                if annex_b_bindings.is_empty() {
                    return None;
                }
                let mut current = Some(scope);
                while let Some(scope_id) = current {
                    let found = annex_b_bindings
                        .get(&scope_id)
                        .and_then(|names| names.get(identifier.name.as_str()))
                        .copied();
                    if found.is_some() {
                        return found;
                    }
                    current = scopes[scope_id.index()].parent;
                }
                None
            });
        if let Some(binding_id) = binding {
            let binding_index = binding_id.index();
            let binding_owner = owners[bindings[binding_index].scope.index()];
            let lexical_owner = owners[scope.index()];
            let reference_owner = reference_owner(
                nodes,
                &scope_ids,
                &owners,
                node,
                identifier.span,
                lexical_owner,
            );
            if !type_only && reference_owner != binding_owner {
                bindings[binding_index].captured = true;
            }
        }
        references.push(Reference {
            span: identifier.span,
            name: identifier.name.to_string(),
            scope,
            binding,
            read: flags.is_read(),
            write: flags.is_write(),
            type_only,
        });
    }
    references.sort_by_key(|reference| (reference.span.start, reference.span.end));

    for binding in &bindings {
        scopes[binding.scope.index()].bindings.push(binding.id);
    }
    for scope in &mut scopes {
        scope.bindings.sort_by_key(|binding_id| {
            let binding = &bindings[binding_id.index()];
            (binding.span.start, binding.span.end)
        });
    }

    ScopeAnalysis {
        scopes,
        bindings,
        references,
    }
}

fn dangling_var_scope(
    scoping: &Scoping,
    nodes: &AstNodes<'_>,
    symbol_id: SymbolId,
    scope_ids: &HashMap<OxcScopeId, ScopeId>,
) -> Option<ScopeId> {
    let declaration = nodes.get_node(scoping.symbol_declaration(symbol_id));
    scoping
        .scope_ancestors(declaration.scope_id())
        .find(|scope| scoping.scope_flags(*scope).is_var())
        .and_then(|scope| scope_ids.get(&scope).copied())
}

/// Dono de execução de uma referência para fins de captura em closure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// Programa (top level): referências diretas não precisam de célula.
    Program,
    /// Corpo de função, arrow ou bloco estático de classe.
    Scope(ScopeId),
    /// Inicializador de campo de classe, que a especificação avalia como
    /// função separada (instância) ou invocada no define da classe (estático).
    Field(NodeId),
}

/// Devolve o dono da execução da referência `node`, tratando o inicializador
/// de campo de classe como fronteira de função quando não há outra função
/// entre a referência e o campo.
fn reference_owner(
    nodes: &AstNodes<'_>,
    scope_ids: &HashMap<OxcScopeId, ScopeId>,
    owners: &[Owner],
    node: &AstNode<'_>,
    span: Span,
    lexical_owner: Owner,
) -> Owner {
    let Some(property_id) = field_initializer_property(nodes, node.id(), span) else {
        return lexical_owner;
    };
    let property_scope = nodes.get_node(property_id).scope_id();
    let Some(&property_scope) = scope_ids.get(&property_scope) else {
        return lexical_owner;
    };
    // Se a referência está numa função aninhada dentro do campo, o dono
    // lexical já é essa função; o campo não muda a fronteira.
    if owners[property_scope.index()] == lexical_owner {
        Owner::Field(property_id)
    } else {
        lexical_owner
    }
}

fn field_initializer_property(nodes: &AstNodes<'_>, node_id: NodeId, span: Span) -> Option<NodeId> {
    for ancestor in nodes.ancestors(node_id) {
        let value_span = match ancestor.kind() {
            AstKind::PropertyDefinition(definition) => definition.value.as_ref().map(GetSpan::span),
            AstKind::AccessorProperty(property) => property.value.as_ref().map(GetSpan::span),
            _ => continue,
        };
        if value_span.is_some_and(|value| value.start <= span.start && span.end <= value.end) {
            return Some(ancestor.id());
        }
    }
    None
}

fn scope_kind(flags: ScopeFlags, node_kind: Option<AstKind<'_>>) -> ScopeKind {
    if flags.is_top() {
        ScopeKind::Program
    } else if flags.is_arrow() {
        ScopeKind::Arrow
    } else if flags.is_function() {
        ScopeKind::Function
    } else if flags.is_class_static_block() {
        ScopeKind::ClassStaticBlock
    } else if flags.is_catch_clause() {
        ScopeKind::Catch
    } else if flags.is_block() {
        if matches!(node_kind, Some(AstKind::Class(_))) {
            ScopeKind::Class
        } else {
            ScopeKind::Block
        }
    } else {
        ScopeKind::Other
    }
}

fn binding_kind(nodes: &AstNodes<'_>, declaration: NodeId) -> BindingKind {
    match nodes.kind(declaration) {
        AstKind::FormalParameter(_) | AstKind::BindingRestElement(_) => BindingKind::Parameter,
        AstKind::CatchParameter(_) => BindingKind::CatchParameter,
        AstKind::Function(_) => BindingKind::Function,
        AstKind::Class(_) => BindingKind::Class,
        AstKind::VariableDeclarator(_) => match nodes.parent_kind(declaration) {
            Some(AstKind::VariableDeclaration(declaration)) => match declaration.kind {
                VariableDeclarationKind::Var => BindingKind::Var,
                VariableDeclarationKind::Let => BindingKind::Let,
                VariableDeclarationKind::Const => BindingKind::Const,
                VariableDeclarationKind::Using => BindingKind::Using,
                VariableDeclarationKind::AwaitUsing => BindingKind::AwaitUsing,
            },
            _ => BindingKind::Other,
        },
        AstKind::ImportSpecifier(_)
        | AstKind::ImportDefaultSpecifier(_)
        | AstKind::ImportNamespaceSpecifier(_)
        | AstKind::TSImportEqualsDeclaration(_) => BindingKind::Import,
        _ => BindingKind::Other,
    }
}

fn binding_requires_tdz(nodes: &AstNodes<'_>, declaration: NodeId, kind: BindingKind) -> bool {
    match kind {
        BindingKind::Let
        | BindingKind::Const
        | BindingKind::Using
        | BindingKind::AwaitUsing
        | BindingKind::Class => true,
        BindingKind::Parameter => !parameter_list_is_simple(nodes, declaration),
        BindingKind::CatchParameter => !catch_parameter_is_simple(nodes, declaration),
        BindingKind::Var | BindingKind::Function | BindingKind::Import | BindingKind::Other => {
            false
        }
    }
}

fn parameter_list_is_simple(nodes: &AstNodes<'_>, declaration: NodeId) -> bool {
    let Some(AstKind::FormalParameters(parameters)) = nodes.parent_kind(declaration) else {
        return true;
    };
    parameters.rest.is_none()
        && parameters
            .items
            .iter()
            .all(|item| matches!(item.pattern.kind, BindingPatternKind::BindingIdentifier(_)))
}

fn catch_parameter_is_simple(nodes: &AstNodes<'_>, declaration: NodeId) -> bool {
    let AstKind::CatchParameter(parameter) = nodes.kind(declaration) else {
        return true;
    };
    matches!(
        parameter.pattern.kind,
        BindingPatternKind::BindingIdentifier(_)
    )
}
