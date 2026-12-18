# STATUS

Atualizado em: 2026-12-18.

## Resumo

- **Versão do workspace: `0.1.5`** — o número de patch sobe a cada tarefa concluída (próxima: `0.1.6`).
- **Fase 0 (Fundação) concluída: 10 de 10 tarefas.**
- **Fase 1 (Front-end) concluída: 4 de 4 tarefas (FE-01, FE-02, FE-03 e FE-04).**
- **Fase 2 (Valores e memória) em andamento: 1 de 7 tarefas (MEM-01).**
- Total: 15 de 95 tarefas concluídas; faltam 80. Fases 3 a 9 ainda não iniciadas.
- Próxima tarefa recomendada: **MEM-02** (Heap e alocação de células).
- Repositório publicado em `https://github.com/Wesley-Fernandes/atom.git`: branch `main` rastreando `origin/main` (commit inicial `5df98d7`) e CI verde no GitHub (último run verificado `50324920322`, Windows e Linux).
- Pendências organizadas no [GitHub Project ATOM](https://github.com/Wesley-Fernandes/atom/projects): 95 cards (15 `Done`, 80 `Todo`), campos `Status` e `Fase` e views `Todas as tarefas`, `Board`, `Pendências` e `Fase 1 — Front-end`. A regra de conclusão em `docs/AGENTS.md` exige sincronizar os cards com `cargo xtask project sync` (executado a cada entrega).

## Progresso por fase

| Fase | Arquivo de tarefas | Concluídas | Total |
|---|---|---|---|
| 0 — Fundação | [tasks/fase-0-fundacao.md](tasks/fase-0-fundacao.md) | 10 | 10 |
| 1 — Front-end | [tasks/fase-1-front-end.md](tasks/fase-1-front-end.md) | 4 | 4 |
| 2 — Valores e memória | [tasks/fase-2-valores-e-memoria.md](tasks/fase-2-valores-e-memoria.md) | 1 | 7 |
| 3 — Bytecode e interpretador | [tasks/fase-3-bytecode-e-interpretador.md](tasks/fase-3-bytecode-e-interpretador.md) | 0 | 12 |
| 4 — Biblioteca padrão | [tasks/fase-4-biblioteca-padrao.md](tasks/fase-4-biblioteca-padrao.md) | 0 | 12 |
| 5 — Runtime | [tasks/fase-5-runtime.md](tasks/fase-5-runtime.md) | 0 | 10 |
| 6 — Compatibilidade com Node | [tasks/fase-6-compatibilidade-node.md](tasks/fase-6-compatibilidade-node.md) | 0 | 19 |
| 7 — Node-API | [tasks/fase-7-node-api.md](tasks/fase-7-node-api.md) | 0 | 5 |
| 8 — Performance | [tasks/fase-8-performance.md](tasks/fase-8-performance.md) | 0 | 11 |
| 9 — Robustez | [tasks/fase-9-robustez.md](tasks/fase-9-robustez.md) | 0 | 5 |

## O que a Fase 0 entregou

- **Workspace Rust (edition 2024, MSRV 1.85, resolver 3)** com 14 crates em `crates/` e o crate `xtask`. Cada crate tem `README.md` (≤ 80 linhas) com função, API e invariantes. O grafo de dependências já está declarado nos `Cargo.toml`; os crates ainda não têm implementação de motor (Fase 0 só cria a fundação).
- **Repositório**: `.gitattributes` (`eol=lf`), `.gitignore`, `.ignore` (ignora `target/`, submódulos e resultados), submódulo raso `tests/test262` no commit `b990dfe909277708b896ad9cada0636db1c377f5`.
- **`cargo xtask`** (alias em `.cargo/config.toml`), sem bash/make e sem dependências externas:
  - `check`, `lint`, `test <crate> [nome]`, `test --changed`, `test --all`, `t262`, `bench`.
  - Cada passo mostra resumo e no máximo as 5 primeiras falhas; log completo em `target/xtask/`.
  - `--changed` lê `git status --porcelain`, usa `tests/map.toml` e faz fechamento reverso do grafo de dependências: alterar `atom_node` ou `js/node/` roda só `atom_node`; alterar `atom_gc` roda também todos os dependentes (`atom_objects`, `atom_interp`, `atom_builtins`, `atom_jit`, `atom_vm`, `atom_runtime`, `atom_node`, `atom_napi`, `atom_cli`). Mudanças em `Cargo.toml`, `tests/map.toml` ou no test262 rodam tudo o que está mapeado.
- **Harness do test262**:
  - Motor de validação atual: `node` (v26.15.0). O runner Node (`xtask/src/t262/node_runner.mjs`) cobre variantes sloppy/strict/onlyStrict/noStrict/raw/módulo, `async`/`$DONE`, `includes`, `$262`, erros negativos de parse/resolution/runtime.
  - `tests/map.toml` liga os 14 crates a 20 pastas pequenas do test262 e a prefixos de fixtures.
  - Allowlist por motor em `tests/t262/allow-node.txt` (238 entradas). Ela **só cresce**: `--update-allowlist` adiciona testes que passaram e se recusa a alterar a lista se algum teste aprovado regredir; sem a flag, regressões falham e testes ainda não aprovados são apenas reportados.
  - Execução mapeada atual: 242 testes selecionados → 237 passam, 5 são pulados (4 com feature `tail-call-optimization`, que o Node/V8 não implementa, e 1 com `source-phase-imports`, não suportada pelo linker do runner Node) e 0 falham.
- **Benchmarks** (`bench/`): scripts autocontidos para `startup`, `richards`, `deltablue`, `raytrace`, `splay` e `navier-stokes`; baseline em `bench/baseline.json` para `node` v26.15.0, `node --jitless` e Bun 1.4.5. Resultados por execução ficam em `bench/results/` (ignorado pelo git).
- **CI** (`.github/workflows/ci.yml`): matrix `windows-latest` e `ubuntu-latest`, checkout raso do test262, Node 26, Rust stable com rustfmt/clippy, cache do Cargo e passos `cargo xtask check`, `lint` e `test --all`. Validado no GitHub real no run `50193856276`: `verify (windows-latest)` e `verify (ubuntu-latest)` passaram.
- **Documentação**: roadmap dividido em `docs/tasks/` (uma fase por arquivo); visão geral em `docs/ATOM_ROADMAP.MD`; 5 ADRs iniciais em `docs/adr/` (valores, GC, bytecode, frames com JIT/deopt, JIT Cranelift); este `STATUS.md`.
- **Visualizador de docs** (`index.html`): leitura em tempo real dos `.md` com Tailwind/marked/Lucide em dark mode; barra de progresso no topo de `STATUS.md` calculada pelas checkboxes das fases (percentual, tarefas restantes, fase atual e pips por fase); descoberta automática de novos `.md` em `docs/adr`, `docs/adrs`, `docs/tasks`, `docs`, `tests/t262`, `bench` e `xtask` (ao carregar, ao voltar o foco da janela ou pelo botão Recarregar).

## O que a Fase 1 entregou até agora

- **FE-01 — parser de script e módulo (`atom_parser`)**:
  - Dependências `oxc_parser`, `oxc_allocator`, `oxc_ast`, `oxc_span`, `oxc_syntax` e `oxc_diagnostics` na linha `0.75.0` (MSRV 1.85), registradas na [ADR 0006](adr/0006-front-end-oxc.md).
  - API pública: `SourceKind::{Script, Module}`, `parse`, `parse_script`, `parse_module`, `Parsed { program, module_record }` e `SyntaxError { message, line, column, offset }`; reexporta `Allocator`, `Program`, `Span` e `ModuleRecord`.
  - `SyntaxError` usa o primeiro diagnóstico do `oxc`: linha e coluna 1-based (coluna em unidades UTF-16, reconhecendo LF, CR, CRLF, U+2028 e U+2029), `offset` em bytes UTF-8 e `Display` `mensagem (linha:coluna)`. Regex inválida é rejeitada no parse (`parse_regular_expression: true`).
  - Script usa `SourceType::cjs()` e módulo usa `SourceType::mjs()` (top-level await e contexto de módulo). Early errors semânticos (`import`/`export` fora de módulo, `with`/octal em strict mode) foram ligados na FE-03 via `oxc_semantic::SemanticBuilder::with_check_syntax_error(true)`.
  - 17 testes unitários em `crates/atom_parser/src/tests.rs` e fixtures em `tests/fixtures/parser/` (`script.js`, `module.mjs`, `error-location.js` e `README.md`).
- **FE-02 — análise de escopo (`atom_parser`)**:
  - Dependência `oxc_semantic = "0.75.0"` (mesma linha do parser; transitivas `oxc_cfg`, `oxc_ast_visit`, `petgraph` etc. no `Cargo.lock`), registrada na [ADR 0006](adr/0006-front-end-oxc.md).
  - API pública própria, sem empréstimos da AST ou de tipos `oxc`: `analyze_scopes(&Program<'_>) -> ScopeAnalysis`, `ScopeAnalysis { scopes, bindings, references }` com `binding(id)` e `scope(id)`, `Scope { id, parent, kind, span, strict, bindings }`, `Binding { id, name, kind, scope, span, captured, tdz }`, `Reference { span, name, scope, binding, read, write, type_only }`, `ScopeId`/`BindingId`, `ScopeKind` e `BindingKind`; `Display` determinístico usado nos snapshots.
  - Escopos em ordem de criação (programa `#0` primeiro, pai antes dos filhos), `strict` de módulo/diretivas, classe com escopo strict próprio e bloco estático com dono de função. `captured` marca referências de valor (`!type_only`) a partir de outra função/arrow/bloco estático ou inicializador de campo de classe; `tdz` marca `let`/`const`/`using`/`await using`/`class`, parâmetros não simples e catch com destructuring. Símbolos Annex B de função em `if` (sloppy) são associados ao escopo `var` mais próximo.
  - 13 testes unitários em `crates/atom_parser/src/scope_tests.rs` (total de 30 no crate) e 3 fixtures com snapshots em `tests/fixtures/parser/` (`scope-basic.js`, `scope-module.mjs`, `scope-tdz.js` e seus `.snap`). O código foi dividido em `crates/atom_parser/src/scope/{mod.rs, model.rs, analysis.rs}` para respeitar o limite de 500 linhas por arquivo.
- **FE-03 — early errors (`atom_parser`)**:
  - `parse` aplica `SemanticBuilder::with_check_syntax_error(true)` após o parser sem diagnósticos e converte o primeiro erro em `SyntaxError` com a mesma conversão de linha/coluna UTF-16 e offset; `analyze_scopes` segue sem checker. `crates/atom_parser/src/early_errors.rs` complementa as colisões de binding `import` no topo do módulo que o `oxc_semantic` 0.75 não reporta.
  - Cobre `import`/`export` fora de módulo ou fora do topo, export não definido, redeclarações léxicas/`var`/catch/`switch`/parâmetros duplicados e `"use strict"` com parâmetros não simples, `with`/`delete`/octal/variáveis restritas em strict mode, `break`/`continue`/labels, construtor duplicado, `super`, `arguments` em campo/bloco estático, nomes privados, `for..in`/`for..of` com inicializador/múltiplos declaradores, `new.target`/`import.meta` fora do contexto e declarações de função em posições inválidas.
  - 13 testes unitários em `crates/atom_parser/src/early_error_tests.rs` (total de 43 no crate), incluindo 12 casos negativos de parse lidos do test262 (`phase: parse`, `type: SyntaxError`; módulo e `onlyStrict`) e verificação de linha/coluna/offset UTF-8/UTF-16 em erro semântico multilinha.
- **FE-04 — TypeScript e TSX (`atom_parser`)**:
  - Dependências `oxc_transformer = "0.75.0"`, `oxc_codegen = "0.75.0"` e `oxc_sourcemap 3.x` (transitivas no `Cargo.lock`); `oxc-browserslist` fixado em `2.0.13` (`2.0.14+` mudou o tipo `Version` e `0.75.1` exige Rust 1.86), registrado na [ADR 0006](adr/0006-front-end-oxc.md).
  - API pública `Language::{TypeScript, Tsx}`, `Transpiled { code, source_map }` e `transpile(source, kind, language, source_path)`; pipeline `Parser` TS/TSX → early errors (`SemanticBuilder`) → `Transformer` com `Scoping` → `Codegen` com source map v3 (`sources`, `sourcesContent`, `mappings`). Nenhum tipo `oxc` vaza da API e não há checagem de tipos.
  - Remove tipos/interfaces/`declare`/membros `abstract`/`import type`/`as`/`satisfies`, transforma `enum` (IIFE com reverse mapping) e `namespace` (IIFE aninhada), e compila JSX no runtime clássico `React.createElement`/`React.Fragment` sem imports automáticos e sem `displayName`. `Module` usa alvo ESM (rejeita `export =` e `import = require`); `Script` preserva os transforms CJS clássicos. Todo diagnóstico do parser, semântico ou do transformer (mesmo warnings) vira `SyntaxError` com linha/coluna UTF-16 e offset UTF-8.
  - 20 testes unitários em `crates/atom_parser/src/typescript_tests.rs` e `typescript_error_tests.rs` (total de 63 no crate) e fixtures com saída e source map em `tests/fixtures/parser/` (`typescript.ts`, `typescript.js`, `typescript.js.map`, `tsx.tsx`, `tsx.js`, `tsx.js.map`).

## O que a Fase 2 entregou até agora

- **MEM-01 — `Value` de 64 bits com NaN-boxing (`atom_value`)**:
  - `Value` com `#[repr(transparent)]` sobre `u64`, `Copy`, 8 bytes e alinhamento de `u64` (teste estático), sem ponteiro ou lifetime; `PartialEq`/`Eq`/`Hash` comparam bits canônicos (não a igualdade JavaScript).
  - Layout: região de tags em NaN quieto negativo `0xFFF8_0000_0000_0000`; tag de 3 bits nos bits 50..48, zero nos bits 47..32 e payload de 32 bits nos bits 31..0. Tags `0` `undefined`, `1` `null`, `2` `false`, `3` `true`, `4` `empty`, `5` `int32`, `6` `CellId` e `7` reservada.
  - `Value::from_f64` canonicaliza qualquer NaN para `0x7FF8_0000_0000_0000`, preserva `-0.0` como double e normaliza inteiros exatos em `[-2^31, 2^31-1]` para `int32`; `from_bits` valida tags, bits reservados e payloads; `as_f64` converte `int32`/doubles e retorna `ValueError` para não números e padrões reservados (nunca NaN silencioso). `as_bool`, `as_int32`, `as_cell`, `kind` e predicados `is_*` completam a leitura.
  - `CellId` é um `NonZeroU32` em `#[repr(transparent)]`; zero é reservado para "sem célula" (`CellId::new(0) == None`).
  - 17 testes: 10 unitários em `crates/atom_value/src/tests.rs` e 7 de propriedade em `crates/atom_value/tests/properties.rs`, com SplitMix64 determinístico (sem dependência externa) e iterações reduzidas sob Miri. Implementação sem `unsafe`.
  - [ADR 0001](adr/0001-valores.md) atualizada com o layout concreto e as regras de canonicalização.

## ADRs

- [0001 — Valores de 64 bits com NaN-boxing e referências por célula](adr/0001-valores.md)
- [0002 — Heap de células, handles precisos e GC mark-sweep com stress](adr/0002-gc.md)
- [0003 — Bytecode em registradores + acumulador com slots de feedback](adr/0003-bytecode.md)
- [0004 — Frames de execução unificados, prontos para JIT e desotimização](adr/0004-frames.md)
- [0005 — JIT com Cranelift, memória W^X, stack maps e desotimização](adr/0005-jit.md)
- [0006 — Front-end JavaScript/TypeScript sobre a família `oxc`](adr/0006-front-end-oxc.md)

## Verificação local (Windows 10 x64, PowerShell)

- `cargo xtask check` — ok.
- `cargo xtask lint` — `cargo fmt --check` e `cargo clippy --workspace --all-targets -- -D warnings` ok.
- `cargo xtask test atom_parser` — 63 testes passando (17 da FE-01 + 13 da FE-02 + 13 da FE-03 + 20 da FE-04), 0 falhas.
- `cargo xtask test atom_value` — 17 testes passando (10 unitários + 7 de propriedade), 0 falhas.
- `cargo +nightly miri test -p atom_value` — 17 testes passando sob Miri (10 unitários + 7 de propriedade), 0 falhas (nightly `1.102.0-nightly (781473635 2026-12-17)`, componente `miri`).
- `cargo xtask test xtask` — 23 testes passando.
- `cargo xtask project sync --dry-run` — 95 cards conferidos com as checkboxes das 10 fases (15 `Done`, 80 `Todo`, 0 alterações pendentes).
- `cargo xtask test --changed` — 15 crates do workspace (103 testes: 23 do `xtask` + 63 do `atom_parser` + 17 do `atom_value`) + 20 pastas mapeadas do test262 (242 testes: 237 passam, 5 pulados, 0 falhas); allowlist com 238 aprovados e 0 regressões.
- CI remoto (GitHub Actions, runs `50193856276` na Fase 0, `50199515513`/`50199611744` após a FE-01, `50309414011` após a FE-02, `50313510431` após a FE-03 e `50324920322` após a FE-04) — `verify (windows-latest)` e `verify (ubuntu-latest)` verdes com `check`, `lint` e `test --all` (incluindo o test262 mapeado).
- `cargo xtask test --all` (última execução, ainda na Fase 0) — 23 testes de workspace + 242 do test262 mapeado (237 passam, 5 pulados, 0 falhas).
- `cargo xtask bench all --update-baseline` — baseline gravado em `bench/baseline.json` (Fase 0).
- `cargo xtask t262 <pasta>` — validado em pastas com scripts sloppy/strict, módulos ES, `raw+module`, `async`, `includes` e erros negativos de parse/resolution/runtime (Fase 0).
- `index.html` — JavaScript inline validado com `node`/`vm.Script`; parser de progresso confere com as checkboxes das 10 fases (15/95 = 16% após a MEM-01); listagem de diretório do `python -m http.server` normalizada para caminhos com `\` do Windows.

## Pendências e observações

- MEM-01: Miri não está no CI ainda (previsto em REL-02, após MEM-04); a validação local usa `cargo +nightly miri test -p atom_value` (nightly + componente `miri`). `Value::PartialEq` é igualdade de bits canônicos, não `===`/`SameValueZero`; a semântica JavaScript fica para as tarefas que a consomem.
- O CI passou em Windows e Linux, mas o GitHub emite um aviso de depreciação: `actions/cache@v4`, `actions/checkout@v4` e `actions/setup-node@v4` usam Node.js 20 e estão sendo forçados a rodar em Node.js 24. Atualizar as versões das actions é uma pendência de manutenção (sem impacto no resultado atual).
- FE-03: `oxc_semantic` 0.75 não reporta colisões de binding `import` com declaração de topo do módulo; `early_errors.rs` cobre o caso. Regras de propostas mais novas fora da linha 0.75 (ex.: `import defer`/`source`, `using`/`await using` em certos contextos, `obj-rest-before-comma`) ainda escapam do parse e ficam para atualização futura do `oxc` ou tarefa própria.
- FE-04: `oxc-browserslist` fica fixado em `2.0.13` no `Cargo.lock`; versões `2.0.14+` mudaram o tipo `Version` e quebram `oxc_transformer 0.75.0`, enquanto `0.75.1` exige Rust 1.86 (MSRV atual 1.85). Reavaliar ao subir a MSRV ou a linha do `oxc`.
- FE-04: `transpile` não faz checagem de tipos (apenas remove a sintaxe TS e converte diagnósticos sintáticos, semânticos e estruturais do `oxc` em `SyntaxError`); diagnósticos do transformer, inclusive warnings, são tratados como erro. O source map preserva nomes originais com anotações de tipo (ex.: `value: number`) e `sources` usa exatamente o `source_path` recebido.
- O submódulo `tests/node` ainda não foi adicionado (previsto para a Fase 7/ND).
- O teste `annexB/language/statements/labeled/function-declaration.js` está na allowlist por ter passado na validação inicial, embora não esteja ligado a nenhuma pasta do `tests/map.toml`; a allowlist não é reduzida.
