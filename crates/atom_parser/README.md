# atom_parser

## Função

Front-end JavaScript/TypeScript do ATOM: envolve `oxc_parser` para script e módulo (FE-01), análise de escopo com locais, capturadas e TDZ (FE-02), early errors (FE-03) e remoção de tipos TypeScript/TSX com enums, namespaces e JSX (FE-04).

## API

- `SourceKind::{Script, Module}`: modo de parse (script clássico ou módulo ESM).
- `parse(&allocator, source, kind) -> Result<Parsed, SyntaxError>`: parse geral; rejeita erros de sintaxe e early errors semânticos.
- `parse_script` e `parse_module`: atalhos para os dois modos.
- `Parsed { program, module_record }`: AST e registro de módulo emprestados do `Allocator` e do texto-fonte.
- `SyntaxError { message, line, column, offset }`: primeiro diagnóstico do `oxc` (parser ou early error semântico); linha e coluna 1-based (coluna em unidades UTF-16), `offset` em bytes UTF-8; `Display` mostra `mensagem (linha:coluna)`.
- `analyze_scopes(&Program<'_>) -> ScopeAnalysis`: análise semântica de escopos sobre o programa parseado.
- `ScopeAnalysis { scopes, bindings, references }`: dados próprios (sem empréstimos da AST), com `binding(id)`, `scope(id)` e `Display` determinístico para snapshots.
- `Scope { id, parent, kind, span, strict, bindings }` e `ScopeKind::{Program, Function, Arrow, Block, Class, Catch, ClassStaticBlock, Other}`.
- `Binding { id, name, kind, scope, span, captured, tdz }` e `BindingKind::{Var, Let, Const, Using, AwaitUsing, Function, Class, Parameter, CatchParameter, Import, Other}`.
- `Reference { span, name, scope, binding, read, write, type_only }`: `binding` é `None` para nomes globais/não resolvidos.
- Reexporta `Allocator`, `Program`, `Span` e `ModuleRecord` para o compilador consumir a AST dentro da arena.

## Invariantes

- Erros de sintaxe viram `SyntaxError` com linha e coluna; entrada do usuário nunca causa panic.
- `Script` usa `SourceType::cjs()`; `Module` usa `SourceType::mjs()` (top-level await e contexto de módulo).
- Expressões regulares são validadas no parse (`parse_regular_expression: true`).
- Early errors semânticos (ex.: `import`/`export` fora de módulo, redeclarações, `with`/`delete`/octal em strict mode, `super`, `new.target`, `import.meta`, labels e `for..in`/`for..of`) são rejeitados no `parse` via `SemanticBuilder::with_check_syntax_error(true)`; conflitos entre binding importado e declaração de topo do módulo são complementados pela camada própria. `analyze_scopes` só constrói o escopo.
- Escopos saem em ordem de criação (programa primeiro, pai antes dos filhos); classe tem escopo `Class` strict próprio e bloco estático tem dono de função.
- `captured` é verdadeiro quando uma referência de valor (`!type_only`) vem de outra função/arrow/bloco estático ou de inicializador de campo de classe.
- `tdz` é verdadeiro para `let`, `const`, `using`, `await using`, `class` e parâmetros/catch não simples (default, destructuring ou rest).
- Símbolos Annex B de função em `if` (sloppy) são ligados ao escopo `var` mais próximo; spans são bytes UTF-8.
- O parser não depende de V8 nem de JavaScriptCore.
- Nenhuma dependência externa é adicionada sem ADR (ver ADR 0006).
- `unsafe` não é permitido neste crate.
