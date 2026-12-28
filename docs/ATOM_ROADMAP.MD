# ATOM: motor JavaScript/TypeScript do zero, em Rust

**Objetivo:** motor próprio (sem V8 e sem JavaScriptCore) com runtime compatível com o Node.js 26 LTS, buscando superar o Node em desempenho medido.

**Ambiente:** Windows 10 x64 primeiro, depois Linux e macOS.

**Estado atual e tarefas:** veja [STATUS.md](STATUS.md) e a lista de fases abaixo em [`docs/tasks/`](tasks/).

---

## 1. O que é nosso e o que vem de biblioteca

**Nosso:** representação de valores, GC, objetos, bytecode, compilador, interpretador, biblioteca padrão, JIT, event loop e APIs do Node.

| Apoio | Crate |
|---|---|
| Parser JS/TS e escopos | `oxc_parser`, `oxc_semantic`, `oxc_transformer` |
| Resolução de módulos | `oxc_resolver` |
| RegExp | `regress` |
| Números e BigInt | `ryu-js`, `num-bigint` |
| Datas | `temporal_rs` |
| Unicode / Intl | `icu` (ICU4X) |
| Geração de código do JIT | `cranelift` |
| Event loop (IOCP no Windows) | `mio` |
| HTTP, TLS, compressão | `httparse`, `hyper`, `h2`, `rustls` (com `ring`), `flate2`, `brotli`, `zstd` |
| WebAssembly | `wasmtime` |
| Observação de arquivos | `notify` |

---

## 2. Estrutura

```
AGENTS.md
crates/
  atom_cli/        atom_parser/     atom_bytecode/   atom_compiler/
  atom_value/      atom_gc/         atom_objects/    atom_interp/
  atom_builtins/   atom_jit/        atom_vm/         atom_runtime/
  atom_node/       atom_napi/
xtask/             # comandos do projeto
js/node/           # módulos node:* em JS/TS
tests/             # fixtures; test262 e testes do Node como submódulos
bench/
docs/              # STATUS.md, adr/, tasks/
```

**Dependências:**

- Base: `value → gc → objects`.
- `interp` e `builtins` não se importam: falam por traits definidas em `objects`.
- `atom_vm` é a única porta do motor. O runtime não acessa o interior.

---

## 3. Divisão entre as ferramentas

| Ferramenta | Papel |
|---|---|
| OpenCode (DeepSeek) | Implementa tarefas do motor |
| Freebuff (DeepSeek) | Implementa em paralelo, em outra worktree e outro crate |
| ChatGPT Luna max | Rascunha ADRs e revisa diffs |

As duas primeiras usam o mesmo modelo, então a revisão fica com o terceiro.

**Prompt de revisão:**

> Esta é a tarefa e este é o diff. Assuma que há erro. Procure falhas de GC (valor sem root), diferenças da especificação ECMAScript, `unsafe` incorreto, testes enfraquecidos e stubs. Liste cada problema com arquivo, linha e um JS que reproduz.

---

## 4. Como testar

| Momento | Comando | O que roda |
|---|---|---|
| Programando | `cargo xtask test atom_gc nome_do_teste` | Um teste |
| Função pronta | `cargo xtask test atom_gc` | Um crate |
| Antes de entregar | `cargo xtask test --changed` | Crates alterados, quem depende deles e as pastas do test262 ligadas |
| CI | `cargo xtask test --all` | Tudo |

- Cada tarefa cria os próprios testes e não depende da ordem de execução.
- Testes unitários ficam em arquivo separado (`tests.rs`), para a IA ler o código sem carregar os testes.
- Fixtures ficam em `tests/fixtures/<área>/`.
- `tests/map.toml` liga cada módulo às pastas do test262 e às fixtures.
- O harness do test262 mantém `tests/t262/allow-node.txt` (uma allowlist por motor): testes aprovados não podem regredir e a lista só cresce com `--update-allowlist`.

---

## 5. Marcos

| Marco | Demonstração |
|---|---|
| M1 | `atom.exe` executa funções e laços |
| M2 | Harness do test262 roda e `language/` passa de 80% |
| M3 | TypeScript com módulos e pacotes npm |
| M4 | Express responde |
| M5 | Addon Node-API carrega |
| M6 | JIT baseline ligado |
| M7 | Supera o Node em cenários publicados |

---

## 6. Tarefas

Cada fase tem seu próprio arquivo em `docs/tasks/`, com as tarefas, dependências e critério de pronto.

| Fase | Arquivo | Tarefas | Concluídas | Destaque |
|---|---|---|---|---|
| 0 — Fundação | [tasks/fase-0-fundacao.md](tasks/fase-0-fundacao.md) | 10 | 10 | workspace, xtask, CI, test262, benchmarks, ADRs |
| 1 — Front-end | [tasks/fase-1-front-end.md](tasks/fase-1-front-end.md) | 4 | 4 | parser, escopos, early errors, TypeScript/TSX |
| 2 — Valores e memória | [tasks/fase-2-valores-e-memoria.md](tasks/fase-2-valores-e-memoria.md) | 7 | 7 | `Value`, handles, GC, shapes, arrays |
| 3 — Bytecode e interpretador | [tasks/fase-3-bytecode-e-interpretador.md](tasks/fase-3-bytecode-e-interpretador.md) | 12 | 12 | bytecode, loop próprio, funções, módulos (**M1**) |
| 4 — Biblioteca padrão | [tasks/fase-4-biblioteca-padrao.md](tasks/fase-4-biblioteca-padrao.md) | 12 | 12 | `Object` a `Intl` e test262 (**M2**) |
| 5 — Runtime | [tasks/fase-5-runtime.md](tasks/fase-5-runtime.md) | 10 | 10 | event loop, loader, CLI, cache, `watch` (**M3**) |
| 6 — Compatibilidade com Node | [tasks/fase-6-compatibilidade-node.md](tasks/fase-6-compatibilidade-node.md) | 19 | 19 | `fs`, `http`, `stream`, Express/Fastify/Koa (**M4**) |
| 7 — Node-API | [tasks/fase-7-node-api.md](tasks/fase-7-node-api.md) | 5 | 5 | `.node`, addons, `sharp` (**M5**) |
| 8 — Performance | [tasks/fase-8-performance.md](tasks/fase-8-performance.md) | 11 | 11 | ICs, GC geracional, JIT Cranelift (**M6**) |
| 9 — Robustez | [tasks/fase-9-robustez.md](tasks/fase-9-robustez.md) | 5 | 5 | fuzzing, Miri, debugger, releases (**M7**) |

Total: 95 tarefas; 95 concluídas (Fases 0 a 9). Versão atual do workspace: 0.1.16. A compatibilidade prática com Node.js e frameworks continua sendo exercitada em `tests/compat` e documentada em [testes-praticos-compatibilidade.md](testes-praticos-compatibilidade.md).

---

## 7. Metas de performance

| Estágio | Comparar com | Meta |
|---|---|---|
| Interpretador | `node --jitless` | Igualar ou superar; startup menor que o do Node |
| JIT baseline | `node` | Pelo menos 2x o interpretador do ATOM |
| JIT otimizador | `node` | Superar em cenários escolhidos |

Nenhuma otimização entra sem benchmark antes e depois.
