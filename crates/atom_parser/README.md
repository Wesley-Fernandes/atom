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
- `Language::{TypeScript, Tsx}` e `Transpiled { code, source_map }`: dialeto e resultado de `transpile` (JavaScript final e source map v3 JSON com `sources`, `sourcesContent` e `mappings`).
- `transpile(source, kind, language, source_path) -> Result<Transpiled, SyntaxError>`: remove tipos, transforma `enum`, `namespace` e JSX e gera o source map; não faz checagem de tipos. `source_path` entra em `sources`.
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
- `transpile` usa `oxc_transformer`/`oxc_codegen` 0.75 sobre a mesma arena e o mesmo `SourceType` estendido para TS/TSX; nenhum tipo `oxc` sai da API. Tipos, interfaces, `declare`, `abstract` e `as`/`satisfies` são apagados; `enum` e `namespace` viram IIFEs (com reverse mapping de enum numérico); JSX usa o runtime clássico `React.createElement`/`React.Fragment`, sem imports automáticos e sem `displayName` injetado.
- `SourceKind::Module` configurou o transformer como ESM (`export =` e `import = require` viram `SyntaxError`); `SourceKind::Script` preserva os transforms CJS clássicos (`module.exports`/`require`). Todo diagnóstico do parser, semântico ou do transformer (mesmo warnings) vira `SyntaxError` com a posição convertida; entrada malformada nunca causa panic.
- O `Cargo.lock` fixa `oxc-browserslist` em `2.0.13`: versões 2.0.14+ mudaram o tipo de `Version` e quebram `oxc_transformer 0.75.0` (ver ADR 0006); `oxc_transformer 0.75.1` exige Rust 1.86, acima da MSRV 1.85.
- O parser não depende de V8 nem de JavaScriptCore.
- Nenhuma dependência externa é adicionada sem ADR (ver ADR 0006).
- `unsafe` não é permitido neste crate.
