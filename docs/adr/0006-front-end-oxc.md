# ADR 0006 — Front-end JavaScript/TypeScript sobre a família `oxc`

- Status: aceita
- Data: 2026-12-17 (revisada na FE-03 em 2026-12-18)
- Tarefas relacionadas: FE-01, FE-02, FE-03, FE-04, RT-04

## Contexto

A Fase 1 precisa de parser ECMAScript completo, análise de escopo, early errors
e remoção de tipos TypeScript/TSX, sem usar V8 nem JavaScriptCore. O roadmap
já previa `oxc_parser`, `oxc_semantic`, `oxc_transformer` e `oxc_resolver` como
bibliotecas de apoio. As regras do projeto exigem ADR para qualquer crate
externa, MSRV 1.85, `unsafe` apenas em `atom_value`, `atom_gc`, `atom_objects`,
`atom_jit` e `atom_napi`, e erros de sintaxe observáveis como `SyntaxError`
com linha e coluna.

## Decisão

1. **Família `oxc` na linha 0.75 (compatível com Rust 1.85).** Os crates
   `oxc_parser`, `oxc_allocator`, `oxc_ast`, `oxc_span`, `oxc_syntax` e
   `oxc_diagnostics` entram em `atom_parser` com versão fixada na linha
   `0.75.x` (a última que declara `rust-version = "1.85"`). `oxc_semantic`
   entrou na FE-02 na linha `0.75.0`; `oxc_transformer` e `oxc_resolver`
   entram nas tarefas que os usarem, preferencialmente na mesma linha para
   evitar duplicação de tipos.
2. **Fronteira do crate.** `atom_parser` é o único crate que conhece os tipos
   do `oxc`. A API pública expõe nossos próprios tipos de entrada/saída
   (`SourceKind`, `Parsed`, `SyntaxError`) e reexporta apenas o necessário
   para o compilador consumir a AST (`Allocator`, `Program`, spans do `oxc`),
   evitando que o resto do motor dependa diretamente das crates de apoio.
3. **Arena explícita.** O chamador cria `Allocator` e mantém o texto-fonte
   vivo; `parse`, `parse_script` e `parse_module` devolvem `Parsed<'a>`
   emprestado da arena, sem `unsafe` e sem auto-referência. O compilador
   (Fase 3) consome a AST dentro do mesmo escopo da arena.
4. **Erro único e determinístico.** `parse` retorna o primeiro diagnóstico do
   `oxc` convertido para `SyntaxError` com `message`, `line`, `column` (1-based)
   e `offset` (byte UTF-8). A coluna é contada em unidades UTF-16 desde o
   início da linha, como no Node/V8 para strings JS. Diagnósticos sem rótulo
   caem em linha 1, coluna 1; `panicked` sem erro explícito gera um
   `SyntaxError` interno em vez de panic.
5. **Script e módulo explícitos.** `SourceKind::Script` usa `SourceType` de
   script e `SourceKind::Module` liga o modo módulo do `oxc` (com strict mode
   implícito). O `oxc_parser` já rejeita sintaxe exclusiva de strict mode em
   módulo, mas não aplica o early error de `import`/`export` fora de módulo;
   esse diagnóstico fica na camada semântica (`check_module_declaration` do
   `oxc_semantic`), ligada no `parse` desde a FE-03. `Parsed` carrega `Program` e o
   `ModuleRecord` (pedidos de importação/exportação resolvidos pelo parser),
   que a compilação de módulos (BC-11) usará.
6. **Early errors em duas camadas.** O `oxc_parser` detecta os erros de parse
   imediatos; `parse` roda em seguida
   `SemanticBuilder::with_check_syntax_error(true)` e devolve o primeiro
   diagnóstico semântico (redeclarações, `with`/`delete`/octal em strict mode,
   `super`, `new.target`, `import.meta`, labels, `for..in`/`for..of`, classes).
   O `oxc_semantic` 0.75 não reporta colisões de um binding `import` com
   `let`/`const`/`var`/`function`/`class` no topo do módulo; a FE-03 complementa
   essa checagem em `early_errors.rs`. `analyze_scopes` continua construindo só
   o escopo. `SyntaxError` é o único formato de erro de front-end exposto ao
   compilador.
7. **TypeScript e TSX.** FE-04 usa `oxc_transformer` sobre a mesma AST e
   arena, com source maps gerados pelo `oxc_codegen`/`oxc_sourcemap`
   correspondentes à linha 0.75. Nenhum tipo do `oxc` vaza para `atom_value`
   ou para o bytecode.

## Invariantes

- `atom_parser` não usa `unsafe` nem depende de V8/JavaScriptCore.
- Nenhuma crate externa além da família `oxc` (e utilitários transitivos)
  entra no front-end sem nova ADR.
- Todo erro de parse vira `SyntaxError` com linha e coluna 1-based, sem panic
  para entrada do usuário.
- A AST e o `ModuleRecord` só são válidos enquanto `Allocator` e o texto-fonte
  do chamador viverem.
- Testes de parser, escopo, early errors e TypeScript/TSX ficam em módulos de
  teste em `src/` (`tests.rs`, `scope_tests.rs` etc.) e fixtures em
  `tests/fixtures/parser/`, registrados em `tests/map.toml`.

## Consequências

- A linha 0.75 do `oxc` fica abaixo da última versão (0.163 exige Rust 1.98),
  mas atende à MSRV 1.85 sem elevar o toolchain do projeto.
- A AST usa spans em bytes UTF-8 e arena bump; conversões de coluna para
  UTF-16 acontecem apenas na borda de diagnóstico.
- O `oxc_resolver` só entra na Fase 5 (RT-04); se precisar de versão mais nova
  que a linha 0.75, uma ADR de atualização deverá ser escrita.

## Alternativas descartadas

- **Parser próprio:** custo e risco de divergência de especificação muito
  altos para a Fase 1; o roadmap já previa o `oxc` como apoio.
- **`swc` ou `boa_parser`:** também completos, porém o roadmap e a tabela de
  dependências já escolheram o `oxc`, e ele cobre parser, semântica,
  transformação TS/JSX e codegen na mesma família.
- **Expor `ParserReturn`/diagnósticos do `oxc` diretamente:** vazaria a
  dependência para compilador/runtime e deixaria o formato de erro do motor
  acoplado ao `oxc`.

## Revisão

Revisado contra `docs/AGENTS.MD`: sem `unsafe`, sem dependência circular, ADR
antes de adicionar as crates externas, erros com linha/coluna e plano de
testes/fixtures no `tests/map.toml`.
