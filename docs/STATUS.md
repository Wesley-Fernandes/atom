# STATUS

Atualizado em: 2026-12-28.

## Resumo

- **Versão do workspace: `0.1.16`** — o número de patch sobe a cada entrega (próxima: `0.1.17`).
- **Fases 0 a 9 concluídas: 95 de 95 tarefas** marcadas nos arquivos de `docs/tasks/`.
  - 0 — Fundação: 10/10; 1 — Front-end: 4/4; 2 — Valores e memória: 7/7; 3 — Bytecode e interpretador: 12/12.
  - 4 — Biblioteca padrão: 12/12; 5 — Runtime: 10/10; 6 — Compatibilidade com Node: 19/19.
  - 7 — Node-API: 5/5; 8 — Performance: 11/11; 9 — Robustez: 5/5.
- **Compatibilidade prática atual:** `cargo xtask check`, `cargo xtask lint` e `cargo xtask test --changed` passam; os testes reais em `tests/compat` passam para Express 4.21.2, Koa 2.16.0, Fastify 5.2.1, `ws@8.18.3` e Socket.IO 4.8.1; `npm run diagnose:frameworks` carrega todos os pacotes fixados. Detalhes e limitações em [testes-praticos-compatibilidade.md](testes-praticos-compatibilidade.md).
- **Próxima prioridade:** não há tarefa planejada pendente nas fases; o foco passa a ser ampliar a compatibilidade prática (TLS/HTTPS, HTTP/2, testes de framework mais completos e regressões de APIs Node).
- Repositório publicado em `https://github.com/Wesley-Fernandes/atom.git`: branch `main` rastreando `origin/main` (commit inicial `5df98d7`). O CI no GitHub Actions cobre Windows e Linux com `check`, `lint` e `test --all`, além de um job dedicado de Miri e GC stress.
- Pendências organizadas no [GitHub Project ATOM](https://github.com/Wesley-Fernandes/atom/projects): 95 cards, campos `Status` e `Fase` e views `Todas as tarefas`, `Board`, `Pendências` e `Fase 1 — Front-end`. A regra de conclusão em `docs/AGENTS.md` exige sincronizar os cards com `cargo xtask project sync`; o último sync local não foi executado nesta entrega porque o token do GitHub está ausente no ambiente (`GH_TOKEN`, `gh auth login` ou credential helper).

## Progresso por fase

| Fase | Arquivo de tarefas | Concluídas | Total |
|---|---|---|---|
| 0 — Fundação | [tasks/fase-0-fundacao.md](tasks/fase-0-fundacao.md) | 10 | 10 |
| 1 — Front-end | [tasks/fase-1-front-end.md](tasks/fase-1-front-end.md) | 4 | 4 |
| 2 — Valores e memória | [tasks/fase-2-valores-e-memoria.md](tasks/fase-2-valores-e-memoria.md) | 7 | 7 |
| 3 — Bytecode e interpretador | [tasks/fase-3-bytecode-e-interpretador.md](tasks/fase-3-bytecode-e-interpretador.md) | 12 | 12 |
| 4 — Biblioteca padrão | [tasks/fase-4-biblioteca-padrao.md](tasks/fase-4-biblioteca-padrao.md) | 12 | 12 |
| 5 — Runtime | [tasks/fase-5-runtime.md](tasks/fase-5-runtime.md) | 10 | 10 |
| 6 — Compatibilidade com Node | [tasks/fase-6-compatibilidade-node.md](tasks/fase-6-compatibilidade-node.md) | 19 | 19 |
| 7 — Node-API | [tasks/fase-7-node-api.md](tasks/fase-7-node-api.md) | 5 | 5 |
| 8 — Performance | [tasks/fase-8-performance.md](tasks/fase-8-performance.md) | 11 | 11 |
| 9 — Robustez | [tasks/fase-9-robustez.md](tasks/fase-9-robustez.md) | 5 | 5 |

Total: 95 tarefas; 95 concluídas.

## O que as Fases 4 a 9 entregaram

- **Fase 4 — Biblioteca padrão (`atom_builtins`)**: `Object`, `Function`, `Error`, `Symbol`, `globalThis`, `Number`, `Math`, `BigInt`, `String`, `Array`, `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`, `RegExp`, `JSON`, `Date`, `Temporal`, `ArrayBuffer`, `SharedArrayBuffer`, TypedArrays, `DataView`, `Atomics`, `Proxy`, `Reflect` e `Intl`, com cobertura em testes unitários e nas pastas mapeadas do test262. Inclui os métodos legados do Anexo B em `std01_object_annexb.rs` e a instalação do `Function` como construtor real com `Function.prototype.constructor`.
- **Fase 5 — Runtime (`atom_vm`, `atom_runtime`, `atom_cli`)**: API pública do `VmContext`, event loop com fases do Node e threadpool, `nextTick`/timers/`setImmediate`, loader ESM com `oxc_resolver`, CommonJS e interop ESM, cache de bytecode em disco, CLI (`atom arquivo`, `-e`, `-p`, REPL, `init`/`install`/`remove`/`run`), resolução sem extensão, `watch` e `watch --hot`.
- **Fase 6 — Compatibilidade com Node (`atom_node`)**: módulos `node:*` e aliases `atom:*` para `console`, `util`, `process`, `events`, `AbortController`, `Buffer`, `stream`/`stream/web`, `path`, `url`, `querystring`, `string_decoder`, `assert`, `fs`/`fs/promises`, `async_hooks`, `TextEncoder`/`TextDecoder`/`Blob`/`structuredClone`, `net`, `dns`, `tls`, `http`, `https`, `fetch`, `http2`, `WebSocket`, `dgram`, `child_process`, `os`, `tty`, `readline`, `worker_threads`, `cluster`, `crypto`, `zlib`, `vm`, `node:test`, `node:sqlite` e `WebAssembly`. Os fixtures `tests/compat` exercitam servidores e clientes reais para Express, Koa, Fastify, `ws` e Socket.IO.
- **Fase 7 — Node-API (`atom_napi`)**: exportação dos símbolos `napi_*`, tratamento do delay-load de `node.exe`, valores/objetos/funções/erros, references/finalizers/handle scopes, async work/threadsafe functions e carregamento de addons `.node`; `unsafe` fica restrito ao crate e os testes passam com GC stress.
- **Fase 8 — Performance (`atom_jit`, `atom_bytecode`, `atom_gc`, `atom_interp`)**: contadores e profiling, inline caches de propriedades e chamadas, caminhos rápidos de inteiros, GC geracional com write barriers, JIT baseline com Cranelift e stack maps/W^X, OSR, desotimização, otimizador com especulação de tipos, inlining/escape analysis e melhorias de startup.
- **Fase 9 — Robustez**: fuzzing diferencial, Miri e GC stress no CI, debugger com Chrome DevTools, portabilidade Linux/macOS e fluxo de releases/`COMPAT.md`.

## Correções de compatibilidade recentes (2026-12-28)

- **Anexo B em `Object.prototype`**: adicionados `__defineGetter__`, `__defineSetter__`, `__lookupGetter__` e `__lookupSetter__` em `crates/atom_builtins/src/std01_object_annexb.rs`, com busca no protótipo e erros `TypeError` para acessores não chamáveis. `get_own_property_descriptor` em `crates/atom_interp/src/host_impl.rs` passou a devolver descritores de acesso (`get`/`set`) em vez de dados.
- **`net.Server.listen`**: `listening` e o callback agora são notificados de forma assíncrona (`process.nextTick`, com fallback `queueMicrotask`), com `this` ligado ao servidor e retorno do próprio servidor; antes o callback era síncrono, quebrando o bootstrap de frameworks.
- **`Buffer`**: adicionado `Buffer.allocUnsafeSlow` e ajustado o `Buffer` para `safe-buffer`/Express (`res.json()`/ETag).
- **Funções async e geradoras**: `atom_compiler` separa `is_generator` de `is_async`; `atom_interp` cria protótipos distintos para `GeneratorFunction`, `AsyncFunction` e `AsyncGeneratorFunction` e liga `Function.prototype.constructor`. Isso corrige `is-generator-function` e o caminho de `depd` usado pelo Koa.
- **Regressões**: `crates/atom_node/src/compat_tests.rs` cobre Anexo B, `listen`, `Buffer.allocUnsafeSlow`; `crates/atom_interp/src/tests_bc09_10.rs` cobre os protótipos de função e o construtor `Function`.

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
- **MEM-02 — heap e alocação de células (`atom_gc`)**:
  - `Heap<P: CellData>` com tabela `Vec<Option<Cell<P>>>` (índice 0 reservado), free list de índices e `CellId` estável; `Cell<P>` tem cabeçalho `kind()`, `flags()`, `marked()` e payload `data()`/`data_mut()`.
  - `CellData` informa `CellKind` e visita referências com `Tracer`; `write_ref` centraliza escritas de referência (barreira futura); `GcError::OutOfMemory` e limite opcional de células vivas (`set_limit`).
  - Teste aloca 1.000.000 de células (1.000 sob Miri) e valida identidade e contagem.
- **MEM-03 — handles e `HandleScope` (`atom_gc`)**:
  - `RootSet` compartilhado (`Rc<RefCell<...>>`) com `pin(Value) -> RootGuard` e `handle_scope() -> HandleScope`; `HandleScope::handle` devolve `Handle<'scope>` que empresta o escopo e não escapa.
  - `HandleScope` e `RootGuard` registram e removem raízes; `Handle` é `Copy` e lê o `Value` com `get()`; o empréstimo de payload impede manter `&mut Cell` durante `alloc`.
- **MEM-04 — GC mark-sweep com stress (`atom_gc`)**:
  - Marcação iterativa com worklist explícita a partir de raízes (sem recursão nativa); a varredura libera não marcadas para a free list e zera a marca das sobreviventes. `collect()` devolve `CollectionStats { live, freed }`.
  - `ATOM_GC_STRESS=1` (lido por `Heap::new()`) faz coleta completa antes de cada `alloc`; o valor recém-alocado precisa ser enraizado antes da próxima alocação. Testes de `atom_gc` e `atom_objects` passam com e sem stress.
  - 11 testes unitários em `crates/atom_gc/src/tests.rs`, incluindo grafo alcançável, ciclo inalcançável, escopos aninhados, limite/OOM e reutilização de índices. Implementação sem `unsafe`.
- **MEM-05 — strings Latin-1/UTF-16, ropes e internamento (`atom_objects`)**:
  - `StringData::{Linear, Rope}` e `LinearStorage::{Latin1, Utf16}`; strings com todas as unidades `<= 0xFF` ficam em Latin-1, as demais em UTF-16; surrogates isolados são preservados.
  - `concat_strings` cria rope com `CellId` dos filhos e comprimento cacheado; `string_units` achata com pilha explícita (teste com 5.000 elos sem estourar a pilha nativa).
  - `StringInterner` deduplica por conteúdo e prende cada string com `RootGuard` no `RootSet`.
- **MEM-06 — objetos com shapes (`atom_objects`)**:
  - `PropertyKey` em UTF-16 com `array_index` conforme a regra ECMAScript (sem zero à esquerda, máximo `2^32 - 2`); `ShapeTable` com transições de adição e remoção compartilhadas e cache de shapes; `ObjectData` guarda `ShapeId` e slots.
  - `object_set`/`object_delete` atualizam shape e slots (escrita por `write_ref`); `object_own_keys` aplica `[[OwnPropertyKeys]]`: índices de array crescentes, depois chaves nomeadas por ordem de inserção.
  - 5 testes de objetos (ordem, shapes compartilhadas, surrogates em chave, referências sob GC).
- **MEM-07 — arrays por tipo de elemento (`atom_objects`)**:
  - `ArrayData` com `ElementsKind::{Int32, Double, Generic}`, flag `holey`, comprimento `u32` e armazenamento denso até o maior índice escrito; transições irreversíveis `Int32 -> Double -> Generic` preservam os elementos existentes.
  - `array_set` cria buracos em lacunas/índices além do comprimento, `array_delete` marca buraco sem mudar `length`, `array_set_length` ajusta o comprimento e `array_get` devolve `None` para buraco/fora do comprimento; erros de tipo, tamanho ou memória retornam `ObjectError`.
  - 4 testes de arrays (transições, buracos, referências sob GC, rejeição de não arrays). Total do `atom_objects`: 14 testes em `string_tests.rs`, `object_tests.rs` e `array_tests.rs`.
  - [ADR 0007](adr/0007-memoria-objetos-e-arrays.md) registra as decisões de strings, shapes e arrays.

## O que a Fase 3 entregou até agora

- **BC-01 — Instruções com registradores e acumulador, slots de feedback e disassembler (`atom_bytecode`, `atom_compiler`)**:
  - Formato documentado em `crates/atom_bytecode/README.md`: cada instrução é `opcode: u8` + operandos fixos little-endian (`Reg`/`Slot`/`U16` = 2 bytes, `Index`/`Jump` = 4 bytes; `Jump` é deslocamento absoluto em bytes), com acumulador implícito e 105 opcodes (0..=104). Constantes são imaterializadas (`Number(f64)`/`String(Vec<u16>)`), feedback fica fora do código, e a função carrega funções aninhadas, tabela de exceções e posições de origem.
  - API pública: `Op`, `OperandKind`, `operands`, `instruction_len`, `BytecodeBuilder` (emissão, saltos e patch, registradores, feedback, constantes, funções aninhadas, finalização), `Constant`, `FunctionInfo`, `ExceptionEntry`, `SourcePosition`, `decode_instruction`, `read_u16`/`read_u32`, `disassemble` e `verify`. O `verify` rejeita opcode inválido, operando/registrador/feedback fora da faixa, índice de pool/função inválido, salto para o meio de instrução e exceção inconsistente, inclusive em funções aninhadas.
  - `atom_compiler` ganhou a base do compilador sobre `oxc_ast`/`oxc_span` que emite bytecode verificado para scripts, módulos, expressões, funções, classes, `async`/geradores e `try`/`catch`/`finally`; os arquivos foram divididos para caber em 500 linhas (`expr.rs`/`expr_ops.rs`/`expr_extra.rs`, `stmt.rs`/`stmt_control.rs`, `context.rs`). A execução correta dessa semântica será validada nas BC-03 a BC-12.
  - Testes: 5 em `crates/atom_bytecode/src/tests.rs` (montagem/disassembly, saltos absolutos, `verify` inválido, funções aninhadas/exceções, deduplicação do pool) e 5 em `crates/atom_compiler/src/tests.rs` (script com laço, módulo, classes/async/geradores, expressões, erros de sintaxe).
  - Perfis `dev`/`test` do workspace passaram a usar `debug = 1`, `incremental = false` e `debug = 0` nas dependências externas para conter o tamanho de `target/`.
- **BC-02 - Loop do interpretador com pilha própria, sem recursão do Rust (`atom_interp`, `atom_gc`)**:
  - `atom_gc::RootSet` ganhou `rooted_array(len, fill) -> RootArray` (vetor de slots raiz com `get`/`set`/`fill`/`len`) para que os frames do interpretador mantenham acumulador e registradores vivos sem ponteiro ao interior de vetor; `atom_gc` passou a 12 testes (normal e `ATOM_GC_STRESS=1`).
  - `atom_interp` implementa `Interpreter` (`new`, `with_stack_limit`, `with_roots`, `run`, `roots`, `stack`/`stack_mut`), `VmStack` (frames explícitos com `FrameIndex` estável, `caller`, `FrameKind`, limites configuráveis de frames e de slots — padrão 1024 frames / 1 MiB de slots), `Frame` (acumulador no slot 0, registradores em `1..`, slots enraizados no GC) e `RuntimeError`; o loop é iterativo, sem recursão nativa, e um erro desempilha todos os frames. `verify` roda antes de empilhar o frame raiz.
  - Executa bytecode montado à mão para carregar constantes numéricas e imediatos, `LoadReg`/`StoreReg`, `Jump`/condicionais, `Return`, operações binárias e unárias primitivas e igualdade estrita/abstrata do subconjunto imediato; constantes de string e demais opcodes retornam erro explícito até as BC-03 a BC-12.
  - Testes: 10 em `crates/atom_interp/src/tests.rs` (laço somando 1..10, operadores numéricos/bitwise, unários e deslocamentos, igualdades, saltos, fallthrough, erros e desempilhamento, pilha não vazia, limites de frames/slots, slots de frame como raízes do GC). `crates/atom_interp/README.md` documenta API, execução e invariantes.
- **BC-03 — Literais, operadores e coerções (`atom_interp`, `atom_gc`)**:
  - `atom_interp` ganhou o `Runtime` (`JsHeap` com o `RootSet` compartilhado e `StringInterner`), `number.rs` (`number_to_string` conforme `Number::toString` e `parse_string_number` conforme `StringNumericLiteral`, incluindo espaços, `Infinity`, `+`/`-` e prefixos bin/oct/hex), `convert.rs` (`ToBoolean`, `ToNumber`, `ToString`, `ToPrimitive`, `ToPropertyKey`, `typeof`) e `ops.rs` com os operadores binários/unários sobre primitivos (aritmética, bitwise, deslocamentos, comparação e igualdade; `**` segue `Number::exponentiate` e `+` concatena strings via rope).
  - `LoadConst` materializa constantes `String` (unidades UTF-16 internadas no heap) e `Interpreter` expõe `heap()`/`heap_mut()`; `RuntimeError` passou a ter `TypeError`, `OutOfMemory` e `Object` no lugar de `UnsupportedConstant`/`NotNumeric`. Objetos/arrays ainda usam coerções provisórias (`[object Object]` e `join(",")`).
  - `atom_gc::Heap` ganhou `with_roots` e `with_roots_and_stress` para compartilhar o `RootSet` com o interpretador; `atom_gc` passou a 13 testes.
  - Testes: 12 unitários em `atom_interp` (10 de `tests.rs` + 2 de `number.rs`) e 7 de integração em `crates/atom_interp/tests/expressions.rs`, que compilam expressões com `atom_compiler` (nova dev-dependency) e comparam literais, operadores e coerções com resultados conferidos no Node v26.15.0. Total do `atom_interp`: 19 testes, passando também com `ATOM_GC_STRESS=1`.

## ADRs

- [0001 — Valores de 64 bits com NaN-boxing e referências por célula](adr/0001-valores.md)
- [0002 — Heap de células, handles precisos e GC mark-sweep com stress](adr/0002-gc.md)
- [0003 — Bytecode em registradores + acumulador com slots de feedback](adr/0003-bytecode.md)
- [0004 — Frames de execução unificados, prontos para JIT e desotimização](adr/0004-frames.md)
- [0005 — JIT com Cranelift, memória W^X, stack maps e desotimização](adr/0005-jit.md)
- [0006 — Front-end JavaScript/TypeScript sobre a família `oxc`](adr/0006-front-end-oxc.md)
- [0007 — Strings, shapes e arrays sobre células do heap](adr/0007-memoria-objetos-e-arrays.md)

## Verificação local (Windows 10 x64, PowerShell)

- `cargo xtask check` — ok.
- `cargo xtask lint` — `cargo fmt --check` e `cargo clippy --workspace --all-targets -- -D warnings` ok.
- `cargo xtask test atom_parser` — 63 testes passando (17 da FE-01 + 13 da FE-02 + 13 da FE-03 + 20 da FE-04), 0 falhas.
- `cargo xtask test atom_value` — 17 testes passando (10 unitários + 7 de propriedade), 0 falhas.
- `cargo +nightly miri test -p atom_value` — 17 testes passando sob Miri (10 unitários + 7 de propriedade), 0 falhas (nightly `1.102.0-nightly (781473635 2026-12-17)`, componente `miri`).
- `cargo xtask test atom_gc` - 13 testes passando; `ATOM_GC_STRESS=1 cargo xtask test atom_gc` - 13 passando, 0 falhas.
- `cargo xtask test atom_objects` - 14 testes passando; `ATOM_GC_STRESS=1 cargo xtask test atom_objects` - 14 passando, 0 falhas.
- `cargo xtask test atom_bytecode` - 5 testes passando, 0 falhas.
- `cargo xtask test atom_compiler` - 5 testes passando, 0 falhas.
- `cargo xtask test atom_interp` - 56 testes passando (36 unitários: 12 de `tests.rs`, 2 de `number.rs`, 12 de BC-04, 9 de BC-06/BC-08, 5 de BC-09/BC-10 e 8 de BC-11/BC-12; mais 7 de integração em `crates/atom_interp/tests/expressions.rs`), 0 falhas; `ATOM_GC_STRESS=1 cargo xtask test atom_interp` - 56 passando, 0 falhas. O binário `target/release/atom.exe` executa arquivos e `-e` (classes/`super`, geradores, `for-of`, async/await, módulos e `eval`/`Function`) e a recursão infinita termina com erro e código de saída 1.
- `cargo xtask test --changed` na Fase 3 completa: workspace inteiro (177 testes verificando `ok`) + 20 pastas mapeadas do test262 (242 selecionados: 237 passam, 5 pulados por features que o Node não implementa, 0 falhas). O harness do test262 roda com o motor `node`, então ele não executa o ATOM.
- `cargo xtask project sync --dry-run` - não executado nesta entrega: token do GitHub ausente no ambiente (`GH_TOKEN`, `gh auth login` ou credential helper).
- `cargo xtask test xtask` - 23 testes passando.
- `cargo xtask project sync --dry-run` - não executado nesta entrega: token do GitHub ausente no ambiente (`GH_TOKEN`, `gh auth login` ou credential helper). Os cards do GitHub Project ATOM ficam com a BC-03 pendente até rodar `cargo xtask project sync`.
- `cargo xtask test --changed` - 15 crates do workspace (159 testes: 23 do `xtask` + 63 do `atom_parser` + 17 do `atom_value` + 13 do `atom_gc` + 14 do `atom_objects` + 5 do `atom_bytecode` + 5 do `atom_compiler` + 19 do `atom_interp`) + 20 pastas mapeadas do test262 (242 testes: 237 passam, 5 pulados, 0 falhas); allowlist com 238 aprovados e 0 regressões.
- CI remoto (GitHub Actions, runs `50193856276` na Fase 0, `50199515513`/`50199611744` após a FE-01, `50309414011` após a FE-02, `50313510431` após a FE-03 e `50324920322` após a FE-04) — `verify (windows-latest)` e `verify (ubuntu-latest)` verdes com `check`, `lint` e `test --all` (incluindo o test262 mapeado).
- `cargo xtask test --all` (última execução, ainda na Fase 0) — 23 testes de workspace + 242 do test262 mapeado (237 passam, 5 pulados, 0 falhas).
- `cargo xtask bench all --update-baseline` — baseline gravado em `bench/baseline.json` (Fase 0).
- `cargo xtask t262 <pasta>` — validado em pastas com scripts sloppy/strict, módulos ES, `raw+module`, `async`, `includes` e erros negativos de parse/resolution/runtime (Fase 0).
- `index.html` - JavaScript inline validado com `node`/`vm.Script`; parser de progresso confere com as checkboxes das 10 fases (24/95 = 25% após a BC-03); listagem de diretório do `python -m http.server` normalizada para caminhos com `\` do Windows.

## Pendências e observações

- MEM-01: Miri não está no CI ainda (previsto em REL-02, após MEM-04); a validação local usa `cargo +nightly miri test -p atom_value` (nightly + componente `miri`). `Value::PartialEq` é igualdade de bits canônicos, não `===`/`SameValueZero`; a semântica JavaScript fica para as tarefas que a consomem.
- MEM-04: o GC é mark-sweep stop-the-world; `write_ref` é o ponto central da barreira, ainda sem custo incremental, e o stress coleta antes de cada alocação. Miri/GC stress no CI continuam previstos em REL-02.
- MEM-05 a MEM-07: ainda não há símbolos, descritores/atributos de propriedade, modo dicionário/esparso de arrays nem coleta das chaves da tabela de shapes; `ArrayData` materializa slots até o maior índice escrito e limita `length` a `u32`.
- O CI passou em Windows e Linux, mas o GitHub emite um aviso de depreciação: `actions/cache@v4`, `actions/checkout@v4` e `actions/setup-node@v4` usam Node.js 20 e estão sendo forçados a rodar em Node.js 24. Atualizar as versões das actions é uma pendência de manutenção (sem impacto no resultado atual).
- FE-03: `oxc_semantic` 0.75 não reporta colisões de binding `import` com declaração de topo do módulo; `early_errors.rs` cobre o caso. Regras de propostas mais novas fora da linha 0.75 (ex.: `import defer`/`source`, `using`/`await using` em certos contextos, `obj-rest-before-comma`) ainda escapam do parse e ficam para atualização futura do `oxc` ou tarefa própria.
- FE-04: `oxc-browserslist` fica fixado em `2.0.13` no `Cargo.lock`; versões `2.0.14+` mudaram o tipo `Version` e quebram `oxc_transformer 0.75.0`, enquanto `0.75.1` exige Rust 1.86 (MSRV atual 1.85). Reavaliar ao subir a MSRV ou a linha do `oxc`.
- FE-04: `transpile` não faz checagem de tipos (apenas remove a sintaxe TS e converte diagnósticos sintáticos, semânticos e estruturais do `oxc` em `SyntaxError`); diagnósticos do transformer, inclusive warnings, são tratados como erro. O source map preserva nomes originais com anotações de tipo (ex.: `value: number`) e `sources` usa exatamente o `source_path` recebido.
- BC-01: o prefixo `Wide` previsto na ADR 0003 ainda não foi implementado (registradores e slots são `u16`); o vetor de feedback por instância e os `Value` do pool de constantes ainda não existem no runtime. O compilador já emite bytecode para construções das BC-03 a BC-12 (classes, módulos, geradores, destructuring etc.), mas a semântica de execução correspondente será implementada e validada nas tasks seguintes. O runtime (`atom_runtime`) e os demais crates de execução ainda são stubs.
- BC-03: os itens antigos (`LoadName`/`StoreName`/`DeclareLet`/`TypeofName`, objetos/arrays, chamadas, `Throw` e exceções) foram implementados nas BC-04 a BC-12 e não são mais stubs. `Frame` guarda ambiente léxico, `this`, `new.target` e agora os geradores/async (BC-09/BC-10). `VmStack` usa `Vec<Frame>` com `FrameIndex` estável em vez de chunks (a ADR 0004 continua compatível com o layout lógico de slots).
- BC-04 a BC-12: as BC-04 a BC-12 estão implementadas e cobertas por testes em `crates/atom_interp/src/tests_bc04.rs`, `tests_bc06_08.rs`, `tests_bc09_10.rs` e `tests_bc11_12.rs`, além de casos nas fixtures do test262 mapeadas. Limites conhecidos: `top-level await` em módulos, bindings reais de módulo em ciclos (são snapshot do placeholder), completion de `eval` (só o último valor), `generator.return()` sem executar o `finally` da função, `yield*` aproximado, sem `Symbol.iterator`, sem `Set`/`Map`/`Proxy`/`Reflect`/BigInt, e `atom_runtime` ainda não tem event loop nem loader ESM/CJS.
- O submódulo `tests/node` ainda não foi adicionado (previsto para a Fase 7/ND).
- O teste `annexB/language/statements/labeled/function-declaration.js` está na allowlist por ter passado na validação inicial, embora não esteja ligado a nenhuma pasta do `tests/map.toml`; a allowlist não é reduzida.
