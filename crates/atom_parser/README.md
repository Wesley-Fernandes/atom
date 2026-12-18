# atom_parser

## Função

Front-end JavaScript/TypeScript do ATOM: envolve `oxc_parser` para script e módulo (FE-01), análise de escopo com locais, capturadas e TDZ (FE-02), early errors (FE-03) e remoção de tipos TypeScript/TSX com enums, namespaces e JSX (FE-04).

## API

- `SourceKind::{Script, Module}`: modo de parse (script clássico ou módulo ESM).
- `parse(&allocator, source, kind) -> Result<Parsed, SyntaxError>`: parse geral.
- `parse_script` e `parse_module`: atalhos para os dois modos.
- `Parsed { program, module_record }`: AST e registro de módulo emprestados do `Allocator` e do texto-fonte.
- `SyntaxError { message, line, column, offset }`: primeiro diagnóstico do `oxc`; linha e coluna 1-based (coluna em unidades UTF-16), `offset` em bytes UTF-8; `Display` mostra `mensagem (linha:coluna)`.
- Reexporta `Allocator`, `Program`, `Span` e `ModuleRecord` para o compilador consumir a AST dentro da arena.

## Invariantes

- Erros de sintaxe viram `SyntaxError` com linha e coluna; entrada do usuário nunca causa panic.
- `Script` usa `SourceType::cjs()`; `Module` usa `SourceType::mjs()` (top-level await e contexto de módulo).
- Expressões regulares são validadas no parse (`parse_regular_expression: true`).
- Early errors semânticos (ex.: `import`/`export` fora de módulo, `with` em strict mode) ficam para a FE-03 via `oxc_semantic`.
- O parser não depende de V8 nem de JavaScriptCore.
- Nenhuma dependência externa é adicionada sem ADR (ver ADR 0006).
- `unsafe` não é permitido neste crate.
