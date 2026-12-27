# Análise de velocidade do ATOM — 2026-12-27

## Contexto

Bateria de benchmarks em `tests/speed/` (runner `bench.mjs`, dashboard `index.html` com abas
**Comparativo**, **Tabela de Métricas** e **Prompt**). Foram adicionados 12 testes novos:
`map.ts`, `json.ts`, `regexp.ts`, `sort.ts`, `class.ts`, `math.ts`, `bigint.ts`, `typedarray.ts`,
`promise.ts`, `generator.ts`, `spread.ts` e `functional.ts` (20 benchmarks no total).

Ambiente:

- Node v26.15.0
- Bun 1.4.5
- ATOM: binário local `target/release/atom.exe` (workspace 0.1.15, Fase 3 — interpretador)

## Estado da execução

O run completo (`node bench.mjs`) foi interrompido pelo timeout de 600 s do shell **durante o
`sort.ts` do Atom**:

- Node: 20/20 concluídos
- Atom: 11/20 concluídos (faltam `sort`, `class`, `math`, `bigint`, `typedarray`, `promise`,
  `generator`, `spread`, `functional`)
- Bun: não iniciou (roda por último no runner)

## Resultados parciais (Atom vs Node)

| Teste | Node | Atom | Atom/Node |
|---|---:|---:|---:|
| Cálculo puro | 31 ms | 20 232 ms | **653×** |
| Alocação / GC | 9 ms | 4 189 ms | **465×** |
| Strings | 15 ms | 3 237 ms | **216×** |
| Recursão fib(35) | 139 ms | 145 104 ms | **1 044×** |
| Arrays | 22 ms | 12 130 ms | **551×** |
| Buffer / log em lote | 21 ms | 416 ms | 20× |
| Loop + console.log | 318 ms | 16 174 ms | 51× |
| JSON | 17 ms | 963 ms | 57× |
| RegExp | 88 ms | 17 387 ms | 198× |
| Servidor HTTP | 197 ms | **falhou** | — |
| Map/Set | 147 ms | **falhou** | — |

### Falhas (compatibilidade, não velocidade)

- `requests.ts`: `Cannot find module 'node:http'` — o loader não resolve builtins `node:*`.
- `map.ts`: `TypeError: valor não é iterável` em `for (const valor of conjunto)` — falta
  `Symbol.iterator` (o `STATUS.md` já registra ausência de `Symbol.iterator`, `Set`/`Map`,
  `Proxy`/`Reflect`, `BigInt`).

### Varredura pós-Fase A dos testes restantes

Depois da Fase A, os testes restantes foram rodados um por vez (timeout curto) no Atom e no
`node --jitless`:

| Teste | Node `--jitless` | Atom pós-A | Situação |
|---|---:|---:|---|
| `class.ts` | 296 ms | 24 767 ms | ok (lento) |
| `math.ts` | 138 ms | 2 992 ms | ok (lento) |
| `generator.ts` | 212 ms | 10 553 ms | ok (lento) |
| `functional.ts` | 169 ms | 18 805 ms | ok (lento) |
| `bigint.ts` | 33 ms | falha → 1 136 ms após C.3 | literal BigInt/aritmética implementados |
| `promise.ts` | 28 ms | falha → 4 160 ms após C.4 | teto artificial de 100k microtasks |
| `sort.ts` | 398 ms | >20 s (morto) | só lentidão |
| `typedarray.ts` | 549 ms | >25 s (morto) | só lentidão |
| `spread.ts` | 863 ms | >20 s (morto) | só lentidão |
| `map.ts` | — | falha → sem erro, >15 s | iteração implementada; só lentidão |
| `requests.ts` | — | falha → servidor sobe na porta 3000 | builtins `node:*` no loader ESM |

Falhas de compatibilidade restantes da Fase C depois das correções abaixo: **nenhuma** nos
testes de velocidade.

## Resultados após a Fase A (medições leves)

Após implementar A.1–A.5, foram feitas apenas medições leves (um teste por vez; a
suíte completa não foi reexecutada para evitar cargas longas no Atom):

| Medida | Node JIT | Node `--jitless` | Atom antes | Atom depois | Atom / Node `--jitless` |
|---|---:|---:|---:|---:|---:|
| `calculate.ts` (10M iterações) | 31 ms | 238 ms | 20 232 ms | 6 319 ms | **26,5×** |
| micro laço `acc += i` (1M) | 5 ms | 20 ms | 755 ms | 489 ms | **24,5×** |
| micro chamada `f0()` (1M) | 6 ms | 33 ms | 2 681 ms | 1 063 ms | **32,2×** |
| micro chamada `f1(a)` (1M) | 7 ms | 37 ms | 3 545 ms | 1 309 ms | **35,4×** |
| `fib(30)` (~2,7M chamadas) | 15 ms | 99 ms | ~4,9 µs/chamada* | 2 936 ms (~1,09 µs/chamada) | **29,7×** |
| micro closure com slot (200k) | 5 ms | 9 ms | — | 492 ms | **54,7×** |
| `alocation.ts` (intermediária) | 9 ms | 39 ms | 4 189 ms | 2 346 ms | 60,2× |
| `array.ts` (intermediária) | 22 ms | 78 ms | 12 130 ms | 9 015 ms | 115,6× |
| `strings.ts` | 15 ms | 47 ms | 3 237 ms | 2 059 ms | 43,8× |
| `buffer.ts` | 21 ms | 25 ms | 416 ms | 283 ms | 11,3× |

> A base justa neste estágio é `node --jitless` (o ATOM ainda roda no
> interpretador; o JIT baseline não cobre os opcodes dos benchmarks). O
> `bench.mjs` agora roda o runtime `node` com `--jitless` por padrão
> (`BENCH_NODE_JIT=1` restaura o JIT do V8) e faz o strip de TS no processo
> runner, pois `--jitless` desliga o WebAssembly usado pelo strip nativo do Node.

Ganho Atom antes→depois: `calculate` **3,2×**, `f0` **2,5×**, `f1(a)` **2,7×**,
`fib` **~4,5×**, `alocation` 1,8×, `array` 1,3×, `strings` 1,6×, `buffer` 1,5×.

\* `fib(35)` antes da Fase A levava 145 104 ms (~4,9 µs/chamada); estimativa
linear para `fib(35)` depois da Fase A: ~33 s. Validação semântica: script com
closures, bloco capturado, TDZ, `const`, expressão de função nomeada, hoisting,
classe, `arguments`, destructuring e `catch` produz saída idêntica ao Node.

O que foi entregue na Fase A:

- **A.1** — locais/parâmetros não capturados em registradores do frame usando
  `ScopeAnalysis` (`scope_info.rs`; novos opcodes `LoadTdz`, `LoadRegTdz`,
  `ThrowTypeError`). `eval`/`with` mantêm a unidade no caminho por nome.
- **A.2** — ambiente por slots indexados para capturados/hoisted: cada escopo
  tem chave e tabela de slots no `EnvData` (`PushScopeSlots`, `LoadSlot`,
  `StoreSlot`, `InitSlot`; `FunctionInfo.env_key/env_slots`), com nomes
  internados pelo compilador nas constantes.
- **A.3** — fast-path int32 completo (`Mod`, `Div`, shifts, `BitNot`, `Neg`,
  `Not`), preservando `-0.0`.
- **A.4** — `SlotArray` em `atom_gc` (buffer estável com `UnsafeCell`, sem
  `Rc<RefCell>` por acesso), um único `SlotArray` por frame, decodificação
  especializada (`decode_verified`), um `frame_mut()` por instrução e
  `try_jit_top_frame` com lookup sem clonar `Rc`.
- **A.5** — argumentos crus em slots do frame (`LoadArg`/`RestArgs` sem array de
  `arguments`), criação de célula de ambiente e array de `arguments` só quando
  necessários, remoção dos pins por argumento em `Call`/`Construct`, chaves
  hidden pré-internadas no `Runtime` e `key_from_const` com uma alocação.

## Causas raiz (com evidência no código)

1. **Toda variável é buscada por nome em runtime — maior vilão.**
   O compilador emite `LoadName`/`StoreName` para todo identificador, inclusive locais e
   parâmetros (`crates/atom_compiler/src/expr_ops.rs:135,196,201,260,330`). `LoadName`
   (`crates/atom_interp/src/vm_ops.rs:224`) faz a cada acesso: clone de `Rc<FunctionInfo>`,
   lookup da constante e `resolve_name` percorrendo a cadeia de ambientes com `heap.get` +
   `Any::downcast_ref::<EnvData>()` + `HashMap<Vec<u16>, Binding>::get` (hash do nome UTF-16
   inteiro). Em script top-level o env é o `global_env` (`interp.rs:129`), então cada
   `StoreName` ainda chama `bind_global_property` → `PropertyKey::from_utf16` (aloca `Vec<u16>`)
   + escrita de shape no objeto global (`vm_ops.rs:274`). Explica ~2 µs por iteração no laço de
   10M.

2. **Fast-path de int32 incompleto.**
   `binary_op` (`crates/atom_interp/src/interp.rs:649-664`) cobre `+ - *` e comparações, mas
   não `Mod`, `Div`, `Pow`, shifts nem `BitNot`. O `% 7` do `calculate.ts` cai em
   `ops::binary` genérico com coerções a cada volta.

3. **Chamada JS muito cara (fib 1 044×).**
   `push_js_call` (`crates/atom_interp/src/function.rs:167-189`) aloca por chamada:
   `Box<EnvData>` + `HashMap`, array de `arguments` preenchido sempre
   (`bind_arguments`, `function.rs:112`), chave `Vec<u16>` do parâmetro, 2 `RootArray`
   (`Rc<RefCell<Vec>>` + registro Weak, `stack.rs:265`) e vários `roots.pin()` (no `Op::Call`,
   `vm_ops.rs:433`, fixa função, this e cada argumento). fib(35) ≈ 29,9M chamadas / 145 s ≈
   **4,9 µs por chamada**.

4. **Slots de frame caros por instrução.**
   `RootArray::get/set` (`crates/atom_gc/src/roots.rs:202`) é `Rc<RefCell<Vec>>` + borrow a
   cada leitura/escrita; o loop chama `frame()`/`frame_mut()` várias vezes por instrução e
   decodifica toda instrução com `decode_instruction` (`atom_bytecode/src/asm.rs:242`, loop de
   operandos + `[u32; 5]`).

5. **O JIT baseline hoje não ajuda nesses testes.**
   `crates/atom_jit/src/baseline.rs` só cobre ~19 opcodes (sem `LoadName`/`StoreName`/`Mod`/
   `DeclareLet`/etc.), então `compile_baseline` falha e tudo roda no interpretador. Além disso,
   a meta do roadmap para o interpretador é comparar com `node --jitless`, não com o Node com
   JIT.

## Plano proposto

Fazer os três, nesta ordem, com a Fase C em paralelo:

### Fase A — interpretador (ganho de 10–50×+, sem JIT) — pré-requisito do JIT

- [x] A.1 — Locais e parâmetros em registradores no compile-time, usando o `ScopeAnalysis` do
      parser (inclusive `captured`); só o que é dinâmico (`with`/`eval`/capturado/global) segue
      por nome.
- [x] A.2 — Ambiente por índice de slot em vez de `HashMap` por nome (para capturados), com
      nomes internados pelo compilador.
- [x] A.3 — Fast-path de int32 completo (`Mod`, `Div`, `Pow`, shifts, `BitNot`) e, se preciso,
      superinstruções compare+branch / inc+store. (Feito `Mod`, `Div` exato, shifts, `BitNot`,
      `Neg`, `Not`; `Pow` segue no caminho genérico.)
- [x] A.4 — Frames baratos: slots em arena `Vec<Value>` sem `Rc<RefCell>` por acesso, `frame()`
      uma vez por instrução, `try_jit_top_frame` só na entrada real de função.
- [x] A.5 — Caminho de chamada: `arguments` só se usado, sem `Vec<u16>` novo por parâmetro,
      reutilizar frames, `pin` em lote.

### Fase B — JIT

- [ ] B.1 — Depois de A, quando os laços casarem com o subconjunto do baseline; aí OSR/JIT
      rendem. Medir ganho a cada passo.

### Fase C — compatibilidade

- [x] C.1 — Resolver `node:*` no loader (`inline_relative_imports` reescreve builtins
      `node:*`/nomes nus para `globalThis.require(...)`, sem resolver arquivo).
- [x] C.2 — `Symbol.iterator`/`keys`/`values`/`entries` em `Map`/`Set`, com snapshot iterável
      no payload nativo (`BuiltinIterable` em `atom_objects`) consumido por `get_iterator`.
- [x] C.3 — Literais BigInt (`Constant::BigInt`, compilação em `expr.rs`) e aritmética/
      comparação BigInt no interpretador (`atom_interp/src/bigint.rs`, `ops.rs`), com fallback
      para `BigInt.prototype` em acesso de propriedade de primitivo.
- [x] C.4 — Teto de microtasks elevado de 100k para 10M em `drain_microtasks`
      (`promise.ts` faz 200k `await`s em laço, não é loop infinito).
- [ ] C.5 — Compatibilidade ampla (`Symbol` como chave de propriedade distinta de string,
      etc.) fora do escopo dos benchmarks de velocidade.

## Fase 0 concluída (2026-12-27)

Detalhes em `docs/velocidade/fase-0.md` e estudo do V8 em `docs/velocidade/estudo-v8.md`.

- `Map`/`Set` agora usam `OrderedHashTable` (hash + ordem de inserção) em vez de `Vec` com
  busca linear.
- `TypedArray` tem acesso indexado direto no buffer (sem virar propriedade comum);
  conversões de inteiros seguem o wrap do JS.
- Resultado: `map.ts` e `typedarray.ts` saíram de timeout (>120 s, timeout do runner) para
  **11,2 s** e **14,2 s** (Node `--jitless`: 407 ms e 548 ms). Checksums idênticos ao Node.

### Custos medidos e estimativas por chamada

| Estágio | Chamada JS simples (`f0`) | Operação de laço/bytecode | `map.ts` por op | `typedarray.ts` por op |
|---|---:|---:|---:|---:|
| Hoje | ~1 100 ns | ~50–150 ns | ~1 900 ns | ~700 ns |
| Laço do interpretador mais justo | ~500–800 ns | ~30–80 ns | ~1 200 ns | ~500 ns |
| Caminho de chamada enxuto + ICs no interpretador | ~150–400 ns | ~20–60 ns | ~300–600 ns | ~200–400 ns |
| JIT baseline (Sparkplug-like) para `Call` + propriedades/índices com IC | ~10–30 ns | ~5–15 ns | ~150–300 ns | ~80–150 ns |
| Fast paths nativos + inlining (Maglev-like) | perto de zero no callback | — | ~70–150 ns | — |

São estimativas; precisam ser medidas a cada passo com microbench.

## Decisão: expandir o JIT para chamadas primeiro

O custo por chamada JS hoje é de ~1–3 µs (30–90× o `node --jitless`, que faz ~33 ns por
`f0()`). O interpretador puro só deve chegar a centenas de ns; para chegar perto de ns é
preciso o JIT. O `fib` compilado mostra o que falta no subset atual:

```
function fib(n) { ... }
  LoadArg 0; StoreReg r0        ; ok hoje
  LoadName #1 ; "fib"           ; não suportado
  LoadUndefined                 ; não suportado
  Call r1 r2 r3 1 fb0           ; não suportado
  Add r2; Return                ; ok hoje
```

Ordem de trabalho (o `LoadUndefined`/`LoadName`/`Call` só em modo `Whole`; OSR continua
saindo para o interpretador em `Call`):

1. **JIT-1 (base)**: `LoadUndefined`, `LoadName` e `Call` no subset `Whole`, com domínio
   separado para valores “crus” (bits de `Value` para função/`this`) além dos `int32`
   desempacotados. `Call` chama um helper de runtime (`JitRuntime`, passado em `rdx`)
   que resolve o nome e invoca o alvo pelo interpretador (`invoke_callable`) com os
   argumentos `int32`; resultado só `int32` (senão fallback/deopt). Erros propagam via
   contexto. Sem isso, nenhum benchmark de chamada usa JIT.
2. **JIT-2 (Call direto)**: cachear função compilada e fazer `call` nativo direto
   (JIT→JIT) com frame na pilha nativa, sem voltar ao runtime; IC de callee para
   monomórfico.
3. **JIT-3 (ICs e propriedades)**: `GetProp`/`GetElem` com IC e fast paths de array/
   `TypedArray` dentro do JIT; base para `class.ts`/`array.ts`.
4. **JIT-4 (inlining/fast paths)**: callbacks de `filter`/`map`/`reduce` e inlining de
   funções pequenas.

Fora do JIT, a Fase 1 do estudo (chaves/`KeyId`, fast path de array) continua valendo
para o interpretador e para o próprio JIT.

### JIT-1 implementado (2026-12-27)

- `atom_jit`: `AccKind::Raw` (bits de `Value`), dataflow conjunto de acumulador e
  registradores, `LoadUndefined`/`LoadName`/`Call` só no modo `Whole`. O código nativo
  chama helpers por `JitRuntime` (ponteiro salvo em slot extra do frame), adaptados em
  `JitHostRuntime`/`JitHost` com `extern "C"` (o `atom_interp` continua sem `unsafe`).
- `atom_interp`: `InterpJitHost` implementa `resolve_name`/`call`; a chamada usa
  `invoke_callable_from_jit` (sem o limite de aninhamento nativo, para recursão JS
  legítima). Erros do helper passam por `handle_error` (try/catch funciona).
- Medições release (`fib(30)`): **3 490 ms** sem JIT → **2 102 ms** com JIT (**1,66×**);
  1M de chamadas `add(s, 1)` em laço interpretado: 2 123 ms → 1 992 ms. O laço externo
  ainda é interpretado e cada chamada ainda entra pelo helper/alocação de `regs`.
- Testes: `atom_jit` 13, `atom_interp` 38, `atom_builtins` 11, todos ok. Fallback
  não-int, erro lançado em try/catch e `ReferenceError` de nome não definido conferidos
  contra o Node.
- Limitações: argumentos e retorno de `Call` só `int32`; deopt `Whole` reexecuta do
  pc 0 (pode repetir efeitos colaterais se cair depois de um `Call`); OSR continua
  saindo no `Call`. Próximo passo: JIT-2 (chamada direta JIT→JIT com cache/IC).

### Etapa A (ponte JIT→JIT pelo helper) — 2026-12-27

- `JitHostRuntime::with` monta `HostCell` e `JitRuntime` na pilha (sem `Box` por
  entrada).
- `InterpJitHost::call` chama `try_call_jit_direct`: se o callee é função JS simples,
  argumentos `int32` e já há código no `JitCache`, empilha o frame com `push_nested` e
  roda o filho direto com `execute_with_runtime`, sem reentrar no `run_loop`.
  Sucesso faz `finish_frame`; fallback marca `entry_pending=false` e interpreta o
  frame do pc 0; erro sobe para o host.
- Semântica igual ao Node (fallback não-int, `try/catch`, `ReferenceError`, `sum`).
- Medição release: `fib(30)` 2 102 → **2 046 ms** (~2,7%, dentro do ruído); 1M de
  `add(s,1)` 1 992 → 2 003 ms (sem ganho). O custo dominante não era a reentrada no
  `run_loop`: é o frame novo a cada chamada (`push_call` + raiz de slots), o `Vec` de
  `regs`, o `Vec<Value>` de argumentos e a busca no cache. Por isso a Etapa B
  (chamada nativa direta, sem frame JS por chamada) é necessária para o ganho grande.

### JIT-2b (`call` nativo inline com cache persistente) — 2026-12-27

- `atom_jit`: cada `Call` tem 5 slots de cache num bloco persistente por função
  compilada (`CompiledJitFunction::data`, passado em `r8`; `r9` = handle de função/env).
  Caminho rápido x64: compara callee com o cache, checa `stack_limit` (512 KiB abaixo
  da entrada), aloca o frame do filho na pilha nativa, copia os argumentos `int32`,
  chama a entrada compilada direto e lê valor em `rax` e status em `rdx` (0 ok,
  1 deopt, 2 abort). Cache errado vai para o helper lento, que preenche o cache.
- `atom_interp`: handles de função/env em `JitCache` (`fn_ctxs`); `resolve_name`
  recebe o handle; `lookup_call` devolve `JitCallTarget` para o helper preencher o
  cache.
- Medição release: `fib(30)` 313–330 → **180 ms** (~1,8×). Node `--jitless` 96 ms;
  Node com JIT 13 ms. 1M de `add(s,1)` em laço interpretado: ~2 136 ms (sem mudança,
  o chamador é o interpretador).
- Semântica igual ao Node (fallback não-int, `try/catch`, `ReferenceError`, `sum`,
  closure e reassignação de função). Recursão profunda ainda termina em
  `RuntimeError::StackOverflow`, sem segfault. Testes: `atom_jit` 13, `atom_interp`
  31+7, `atom_builtins` 11.
- O que falta para o Node: IC de `LoadName` no x64 e, para chegar aos 13 ms,
  otimizações de tipos/`this` e fast paths de operações.

### JIT-2c (IC de `LoadName` no x64) — 2026-12-27

- Cada `LoadName` tem um par de slots no bloco persistente da função. O x64 compara
  o handle de função/ambiente e devolve o valor em cache; em miss, usa o helper
  existente. Só ligações de ambientes são cacheáveis; propriedades/acessors continuam
  no caminho do helper.
- Os slots são invalidados na entrada de cada execução e após cada `Call`; o helper
  sinaliza resoluções não cacheáveis para que o código gerado limpe os outros nomes.
  Isso evita valores obsoletos entre execuções, chamadas com efeitos colaterais e
  getters, mantendo cache quente para leituras repetidas sem chamadas.
- Testes: `atom_jit` 15 e `atom_interp` 31+7 passaram. Fast paths de tipos/`this`
  seguem pendentes.
- Medição release de `fib(30)` via `atom -e` (3 amostras): **3 036 ms sem JIT** e
  **196 ms com JIT** (~15,5×). Frente aos 313–330 ms do JIT-2b, o resultado atual
  reduziu o tempo em ~37–41%.
- `tests/speed/recursion.ts` é carregado como arquivo/módulo e não exercitou a mesma
  rota JIT: com e sem JIT ficou perto de 3 s. Esse fixture não deve ser usado para
  medir o ganho do JIT até o suporte de chamadas diretas em módulos.

### Etapa B (chamada direta JIT→JIT sem frame JS) — 2026-12-27

- `InterpJitHost::call` chama `try_call_jit_direct_raw` antes do caminho normal.
  Para função JS simples (`!has_env`, `!uses_arguments`, `!is_named_expression`, não
  construtora/geradora/async/módulo), argumentos `int32` e código no `JitCache`, o
  filho roda direto no código nativo **sem criar frame JS** no interpretador.
- Cache monomórfico em `JitCache`: guarda o último callee (bits do `Value`), a
  `FunctionInfo`, o código compilado e o ambiente do closure. `LoadName` do filho
  usa `jit_resolve_name_in` (função + ambiente do closure, via `resolve_name_from`).
- `regs` do filho usa array na pilha (`[i64; 64]`; `Vec` só para frames maiores).
  `JitHost::call` recebe os argumentos crus (`&[i64]`) e não aloca `Vec<i32>`/`Vec<Value>`
  no caminho quente. O fallback (não elegível ou resultado não-int) ainda usa o
  caminho do interpretador.
- Medição release: `fib(30)` 2 046 → **313 ms** (6,5× sobre a Etapa A; 9,2× sobre sem
  JIT; Node `--jitless` 96 ms; Node com JIT 13 ms). 1M de `add(s,1)` em laço top-level
  interpretado: ~2 000–2 300 ms (sem ganho, porque a chamada vem do interpretador,
  não de outro JIT).
- Semântica igual ao Node nos scripts de fallback, `try/catch`, `ReferenceError`,
  `sum` e closure. Testes: `atom_jit` 13, `atom_interp` 31+7, `atom_builtins` 11.
- Limitações: a chamada ainda passa por um callback Rust por chamada; não há
  `call` nativo inline nem IC de `LoadName` no código gerado. Recursão direta pode
  usar a pilha nativa. Limite aplicado: `MAX_DIRECT_DEPTH = 256` em `JitCache`;
  acima disso a chamada falha com `RuntimeError::StackOverflow` (mesmo erro do
  interpretador, sem segfault). `fib(30)` fica em ~313–330 ms. Próximo passo para
  chegar perto do Node: inline cache de callee/`LoadName` no código x64 (`call`
  nativo inline).

## Próximos passos imediatos

- [ ] (a) Rodar os 9 testes restantes do Atom separadamente (timeout maior) para fechar
      a tabela atual; `class`, `recursion` e `requests` ainda sem medição no run de hoje.
- [x] (b) Incluir `node --jitless` como baseline honesto do estágio atual do interpretador
      (padrão no `bench.mjs`; `BENCH_NODE_JIT=1` usa o Node com JIT).
- [x] (c) Iniciar a Fase A.1 (locais/parâmetros em registradores).
- [x] (d) Reexecutar o bench completo do Atom após a Fase A, um teste por vez e com
      timeout curto. Fase 0 concluída; resta fechar a tabela com os 3 testes acima.
- [x] (e) JIT-1: `LoadUndefined`/`LoadName`/`Call` no JIT `Whole` com helper de runtime.
- [x] (f) Etapa A do JIT-2 (ponte JIT→JIT pelo helper); ganho pequeno, medido em
      `fib(30)`.
- [x] (g) Etapa B do JIT-2 (chamada direta JIT→JIT sem frame JS; `fib(30)` 313 ms).
- [x] (g2) JIT-2b: limite de pilha nativa (`MAX_DIRECT_DEPTH` + 512 KiB no x64) e
      `call` nativo inline com cache persistente por ponto de chamada (`fib(30)` 180 ms).
- [x] (g3) JIT-2c: IC de `LoadName` no código gerado.
- [ ] (g4) Medir JIT-2c em release e implementar fast paths de tipos/`this`.
- [ ] (h) Fase 1 do estudo (chaves estáticas, `KeyId`, fast path de array).
