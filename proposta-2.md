# Proposta 2 — Análise aprofundada e plano revisado (TCP, HTTP e Express)

Data: 29/12/2026

> Continuação de `proposta-1.md`. Direção mantida: **não** embutir outro motor JS
> (V8 / `rusty_v8`, QuickJS, JSC etc.). Todas as melhorias serão feitas no
> próprio motor e runtime do ATOM.

## Contexto e medições atuais

Após concluir as Fases 1–6 e implementar parcialmente a Fase 7 de
`proposta-1.md`, os números mais recentes do harness `throughput-bench.mjs`
(release, 3 amostras de 3 s, keep-alive; p50/p95 em ms) são:

| Servidor | Runtime | 1 conexão: req/s; p50/p95 | 10 conexões: req/s; p50/p95 |
|---|---|---:|---:|
| TCP puro | Node | 23.105; 0,040/0,081 | 74.514; 0,126/0,187 |
| TCP puro | ATOM | 4.799; 0,180/0,256 | 7.634; 1,137/2,379 |
| HTTP puro | Node | 8.217; 0,102/0,176 | 16.498; 0,524/0,874 |
| HTTP puro | ATOM | 1.582; 0,574/1,324 | 1.698; 4,847/7,568 |
| Express | Node | 6.662; 0,130/0,217 | 16.220; 0,530/0,900 |
| Express | ATOM | 307; 2,932/4,907 | 311; 29,183/33,056 |

Distância atual para o Node:

- **TCP puro**: ~4,8× atrás (1 conexão) e ~9,8× atrás (10 conexões).
- **HTTP puro**: ~5,2× atrás (1 conexão) e ~9,7× atrás (10 conexões).
- **Express**: ~21,7× atrás (1 conexão) e ~52,2× atrás (10 conexões).

O problema restante não é mais a falta de `Buffer` nativo nem de `mio::Poll`, e
sim **travas e custos estruturais específicos** na integração do JIT, no IC, no
event loop e na fronteira JS↔Rust do módulo `net`/`http`.

## Diagnóstico detalhado no código atual

### 1. Event loop e camada TCP/HTTP

- **`mio::Poll` descarta os eventos de readiness**
  (`crates/atom_node/src/nd10_13_net_http.rs:506-526`, `1277-1300`).
  `__atom_poll_io` chama `__atom_tcp_poll(timeoutMs)`, mas depois:
  - faz `globalThis.__atom_active_servers.slice()` a cada tick (alocação);
  - cria `[this._id, this._v6_id]` em `_pollAccepts()` (linha `1336`);
  - varre todos os sockets em `globalThis.__atom_active_sockets` chamando
    `sock._pump()`, mesmo nos sockets sem dados;
  - executa um segundo `for` para compactar sockets fechados a cada tick.
- **Sinalização de trabalho de I/O via global JS**
  (`crates/atom_node/src/nd10_13_net_http.rs:1165, 1343` e
  `crates/atom_runtime/src/event_loop.rs:224-237`).
  JS incrementa `globalThis.__atom_io_work` e Rust faz
  `get_global("__atom_io_work")` + `set_global("__atom_io_work", 0)` em toda
  iteração do loop.
- **Vazamento de memória em `EventLoop::phase_trace`**
  (`crates/atom_runtime/src/event_loop.rs:140, 389, 418, 428, 431, 488, 504`).
  Cada iteração do event loop dá 6 `push` em `phase_trace: Vec<LoopPhase>` e
  nunca limpa o vetor. Apenas `crates/atom_runtime/src/tests.rs` lê esse campo.
- **`thread::sleep(1 ms)` redundante após `mio::Poll`**
  (`crates/atom_runtime/src/event_loop.rs:473-484`).
  Quando `last_io_work` passa de `IO_SPIN_WINDOW` (2 ms) e `io_active` é
  `true`, o loop ainda chama `thread::sleep(Duration::from_millis(1))` mesmo
  depois de `poll_io` já ter aguardado no `mio::Poll`. No Windows isso pode
  adicionar ~11–15 ms extras.
- **Restrição importante de leitura no `mio` (Linux vs Windows)**.
  Em `_pump()` (`nd10_13_net_http.rs:1149`), o `while` drena
  `__atom_tcp_try_read_buf` até `WouldBlock`. Em Linux (`epoll`), o `mio` é
  *edge-triggered*, então drenar até `WouldBlock` é obrigatório para não perder
  dados já disponíveis. Não se deve simplesmente interromper na primeira leitura
  quando `count < MAX` sem diferenciar backend ou tratar re-enfileiramento.
- **Custo escondido em `alloc_native_buffer`**
  (`crates/atom_node/src/native_buffer.rs:76-115`).
  Cada leitura TCP com bytes (`nd10_13_net_http.rs:820, 837`):
  - copia para um novo `Vec<u8>` via `buf[..count].to_vec()`;
  - busca `host.get_property(global, &PropertyKey::from_utf8("__atom_buffer_proto"))`;
  - faz `host.roots().pin(obj)` (`RefCell::borrow_mut()` + `Rc::clone` em
    `crates/atom_gc/src/roots.rs:48-62`);
  - faz `host.define_own_property(obj, &PropertyKey::from_utf8("length"), ...)`,
    criando chave e executando transição de shape a cada `Buffer`.
- **Alocações evitáveis no caminho HTTP**
  (`crates/atom_node/src/nd10_13_net_http.rs`):
  - `__atom_http_try_parse_buf` (`975-977`) faz
    `String::from_utf8_lossy(b).into_owned()` antes de parsear e cria
    `PropertyKey::from_utf8(...)` para `"status"`, `"method"`, `"url"`,
    `"version"`, `"headers"`, `"body"` e `"consumed"` a cada request
    (`984-1022`).
  - `this.buffer = this.buffer.slice(outcome.consumed)` (`1577`) roda mesmo
    quando `outcome.consumed === this.buffer.length` (caso comum em
    keep-alive), alocando um `Buffer` vazio novo por request.
  - `ServerResponse.end()` (`1518-1532`) usa `Object.keys(headers)`, laço de
    concatenação e `__atom_http_date()` (`922-925`), que sempre cruza JS→Rust e
    chama `host.intern_utf8(&date)`.
  - `IncomingMessage` (`1425-1440`) e `ServerResponse` (`1469-1480`) fazem
    `super()` + ~13 e ~10 atribuições `this.x = ...` por request no
    interpretador.

### 2. Inline Cache (IC)

- **IC em `HashMap` global em vez de vetor por função**
  (`crates/atom_interp/src/ic.rs:110-144`).
  Todo `GetProp`/`SetProp` (no interpretador e no JIT) calcula hash de
  `(fn_id, feedback_slot)` em `IcTable::prop_ics`.
- **`prune_dead_functions()` em toda atualização de IC**
  (`crates/atom_interp/src/ic.rs:135, 146-158`).
  Cada chamada a `update_prop_ic` aloca um `HashSet<u64>` e percorre todas as
  funções registradas em `function_refs`.
- **Checagem redundante de `has_accessors` em todo hit**
  (`crates/atom_interp/src/jit.rs:369, 477` e
  `crates/atom_interp/src/vm_objects.rs:46`).
  `ShapeId` é imutável na `ShapeTable` (transições geram novos IDs); uma shape
  já validada sem acessores ao entrar no IC não passa a ter acessores depois.

### 3. JIT e fronteira JS↔nativo

- **JIT se desliga para todas as chamadas aninhadas**
  (`crates/atom_interp/src/jit.rs:316-318`).
  Em `call_value`:
  ```rust
  let jit_enabled = std::mem::replace(&mut self.interp.jit.enabled, false);
  let call_result = self.interp.invoke_callable_from_jit(callee, this, &values);
  self.interp.jit.enabled = jit_enabled;
  ```
  No Express (`app(req, res)` → router → layer → `res.send`), quase toda a
  árvore de execução roda como frame aninhado e cai no interpretador.
- **Duas travas impedem chamadas diretas JIT→JIT em código de servidor**
  (`crates/atom_interp/src/jit.rs:117, 665-668, 688`):
  - `last_call_for` recusa alvos com `target.compiled.uses_property`;
  - `direct_target_for` força `arg_kinds = vec![SlotKind::Int32; ...]` e
    recusa `compiled.uses_runtime || compiled.return_kind != SlotKind::Int32`;
  - `try_call_jit_direct_raw` ignora `_this` e `emit.rs` ainda não suporta
    `LoadThis`.
- **Alocações de `Vec` e `RootGuard` no caminho quente do JIT**:
  - `try_jit_top_frame` (`jit.rs:790-791`) aloca `arg_values` e `arg_kinds`
    (`Vec`) antes mesmo de checar se a função é compilável ou está em cache.
  - `call` (`jit.rs:252`) e `call_value` (`jit.rs:296`) alocam `Vec<Value>` em
    toda chamada.
  - `root_result` (`jit.rs:195-197`) chama `roots.pin(value)` (que faz
    `RefCell::borrow_mut()`, `Rc::clone` e insere no `Vec` global de roots em
    `atom_gc/src/roots.rs:48-62`) inclusive para valores imediatos e acumula
    todos os guards até o retorno da função inteira.
- **Subset de opcodes e rejeição da função inteira**
  (`crates/atom_jit/src/codegen.rs:121-143`, `crates/atom_jit/src/emit.rs:376`):
  - `CompileMode::Whole` aborta a função inteira ao encontrar opcodes comuns em
    HTTP/Express (`NewObject`, `NewArray`, `GetElem`, `SetElem`,
    `LoadEnv`/`StoreEnv`, `LoadThis`, `Construct` etc.).
  - Em `emit.rs:376`, `GetProp` falha a compilação inteira se o registrador do
    objeto não for estaticamente `AccKind::Raw` (ex.: `AccKind::Unknown` vindo
    de um merge de branches).
- **Restrição arquitetural para IC inline em x64 (correção da análise inicial)**.
  No layout atual do ATOM:
  - `Value` guarda um `CellId(NonZeroU32)` (`crates/atom_value/src/cell.rs:11`),
    não um ponteiro direto;
  - `Heap::slots` é `Vec<Option<Cell<HeapCell>>>`
    (`crates/atom_gc/src/heap.rs:43`), onde `HeapCell` é um `enum` Rust não
    `#[repr(C)]` (`crates/atom_objects/src/cell.rs:8-15`);
  - `ObjectData::properties` é um `Vec<Value>` indireto
    (`crates/atom_objects/src/object.rs:8-11`).
  
  Portanto, emitir um hit monomórfico x64 de 2–3 instruções como no V8 **exige**
  antes estabilizar o layout de objetos/heap (`#[repr(C)]` com slots inline ou
  tabela de endereços estável). Antes disso, o ganho seguro e rápido vem de
  remover `HashMap`/`Rc::clone`/`has_accessors`/alocações no helper do IC.

### 4. Interpretador (fallback / código frio)

- `run_loop` (`crates/atom_interp/src/interp.rs:171-232`) ainda chama
  `self.stack.top_mut()`, `decode_verified`, atualiza `fault_pc`/`pc` e
  despacha via `self.execute` (`match op`) a cada instrução, sem manter estado
  quente (`code`, `pc`, frame) em variáveis locais nem usar dispatch encadeado.

## Plano revisado (Fases 8 a 12)

### Fase 8 — Event loop, `mio::Poll` por token e higiene do caminho TCP/HTTP ✅ CONCLUÍDA

> **Status:** concluída em 29/12/2026. Testes de `atom_runtime` e `atom_node`
> passando; benchmark: TCP 7.689/10.379 req/s, HTTP 1.846/2.236 req/s e Express
> 364/369 req/s (1/10 conexões).

- Remover `EventLoop::phase_trace` do hot path (restringir a flag de
  debug/teste).
- Remover o `thread::sleep(Duration::from_millis(1))` redundante após
  `mio::Poll` em `event_loop.rs`.
- Fazer `__atom_poll_io` despachar apenas os `listener_id`/`sock_id` retornados
  pelos eventos do `mio::Poll` (mantendo o drain até `WouldBlock` para
  compatibilidade *edge-triggered* no Linux).
- Eliminar `active_servers.slice()`, `[this._id, this._v6_id]` e o loop extra
  de compactação a cada tick; trocar `globalThis.__atom_io_work` por contador
  direto em Rust no `NetTables`.
- Cachear `__atom_buffer_proto` e as chaves de `length`/HTTP; evitar
  `slice(consumed)` quando o buffer é consumido inteiro; parsear HTTP direto de
  `&[u8]` (sem `String::from_utf8_lossy(b).into_owned()`).
- **Aceite**: reexecutar `throughput-bench.mjs` e confirmar ganho em TCP/HTTP
  (1 e 10 conexões) sem crescimento de memória em execuções longas.

### Fase 9 — `FeedbackVector` por função e remoção de alocações no JIT/GC ✅ CONCLUÍDA

> **Status:** concluída em 29/12/2026. Testes de `atom_interp`, `atom_node` e
> `atom_runtime` passando; microbenchmarks (baseline → atual): `GetProp`/`SetProp`
> no interpretador 703 → 658 ms (-6,4%), no JIT 676 → 634 ms (-6,2%), chamadas
> de função 2.743 → 2.321 ms (-15,4%); Express 360 → 372 req/s (1 conexão) e
> 378 → 395 req/s (10 conexões).

- Substituir `IcTable::prop_ics: HashMap<(u64, u16), PropertyIc>` por vetor
  indexado por `feedback_slot` ligado à função / metadados de runtime.
- Retirar `prune_dead_functions()` de `update_prop_ic` (executar apenas em
  ciclo periódico ou GC).
- Validar `has_accessors` apenas na inserção no IC, não nos hits.
- Em `jit.rs`:
  - checar cache/elegibilidade em `try_jit_top_frame` antes de alocar
    `arg_values`/`arg_kinds` (usar buffer na pilha para até 8 argumentos);
  - trocar `Vec<Value>` por buffer na pilha em `call` e `call_value`;
  - em `root_result`, ignorar imediatos e evitar acumular `RootGuard` até o
    retorno da função (liberar/reutilizar no escopo da chamada).
- **Aceite**: queda mensurável no tempo de chamadas e de `GetProp`/`SetProp`
  no Express e em microbenchmarks de propriedade/chamada.

### Fase 10 — Destravar execução JIT real no Express

- Permitir chamadas aninhadas com JIT ativo (remover
  `self.interp.jit.enabled = false` em `call_value`, protegendo profundidade
  apenas por `direct_depth`/`stack_limit`).
- Passar `this` para frames JIT e adicionar suporte a `LoadThis`,
  `LoadEnv`/`StoreEnv`, `NewObject`/`NewArray`, `GetElem`/`SetElem` (fast path
  denso) e `Construct`.
- Permitir deopt pontual em PCs não suportados (e em `GetProp` quando o tipo do
  registrador for `Unknown`) em vez de abortar `CompileMode::Whole` para a
  função inteira.
- Liberar `uses_property`, `uses_runtime` e retornos `Value` em
  `last_call_for` e `direct_target_for`.
- **Aceite**: `app(req, res)` e o caminho quente de `http.createServer`
  executando majoritariamente em código JIT; salto substancial de req/s no
  Express em `throughput-bench.mjs`.

### Fase 11 — Layout de objetos/heap amigável ao JIT + IC inline x64

- Evoluir `ObjectData` / `HeapCell` para layout `#[repr(C)]` estável com slots
  inline (ou tabela de endereços estável sem dupla indireção
  `Vec<Option<Cell<HeapCell>>>` → `Vec<Value>`).
- Emitir no x64 o caminho rápido monomórfico inline de `GetProp`/`SetProp`
  (checagem de tipo/shape + leitura/escrita direta do slot), caindo em helper
  Rust somente em miss/transição/barreira de GC.
- Reduzir custo de alocação de `IncomingMessage` e `ServerResponse` (shape
  pré-aquecida ou construtor nativo rápido quando o JS não customiza).
- **Aceite**: aproximar `GetProp`/`SetProp` e criação de objetos no Express do
  patamar de latência do Node/V8.

### Fase 12 — Interpretador enxuto (código frio / fallback)

- Manter `code`, `pc` e frame atual em variáveis locais no `run_loop`,
  recarregando apenas em `Call`/`Return`/`Throw`/exceções.
- Reduzir overhead de dispatch (avaliação de dispatch encadeado / tabela de
  handlers) para melhorar o desempenho de código não-JIT e aquecimento.
- **Aceite**: melhora consistente em microbenchmarks sob `ATOM_NO_JIT=1` e em
  funções frias do startup/Express.

## Ordem recomendada de execução

1. **Fase 8** (corrige vazamento de memória + destrava escalabilidade de TCP/HTTP).
2. **Fase 9** (elimina gargalos de `HashMap`, `prune_dead_functions` e alocações
   por chamada/IC).
3. **Fase 10** (faz o Express efetivamente rodar no JIT, não só no
   interpretador).
4. **Fase 11** (IC inline real em x64 sem indireção extra).
5. **Fase 12** (enxugamento final do fallback interpretado).
