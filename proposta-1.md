# Proposta 1 — Desempenho do ATOM no caminho HTTP (estudo do V8)

Data: 28/12/2026

## Objetivo

Entender por que o servidor HTTP/Express no ATOM faz ~80 req/s (quando o mesmo
código no Node faz ~14.800 req/s) e definir um plano de melhorias baseado em
como o V8 resolve os mesmos problemas.

## Medições atuais

Máquina local (Windows), cliente Node com `net.Socket` keep-alive, 1 conexão,
`GET /`, jitter de ~0,05 ms por request.

| Servidor | Req/s | Latência média |
|---|---:|---:|
| Node — TCP puro | 24.232 | 0,04 ms |
| Node — HTTP puro (`http.createServer`) | 20.342 | 0,05 ms |
| Node — Express (`api/src/index.ts`) | 14.354 | 0,07 ms |
| ATOM — TCP puro (`net.createServer`) | 295 | 3,39 ms |
| ATOM — HTTP puro (`http.createServer`) | 119 | 8,40 ms |
| ATOM — Express (`api.exe`) | ~80 | ~12 ms |

Microbenchmarks (100 mil iterações, ATOM vs Node):

| Teste | ATOM | Node |
|---|---:|---:|
| laço aritmético (1M de iterações) | 627 ms | 4 ms |
| criar objetos | 371 ms | 8 ms |
| strings | 306 ms | 4 ms |
| chamadas de função (500 mil) | 877 ms | 1 ms |
| `Buffer.from(hex, "hex")` de 70 bytes | 0,76 ms | ~0 ms |

Conclusão das medições:

1. O gargalo é **custo de CPU por request** no runtime, não o `sleep` do event
   loop. Com 1 conexão já são ~12 ms de CPU por request no Express; com mais
   conexões o throughput não sobe e a latência só cresce.
2. Uma parte concreta do custo no caminho de rede é a **conversão para texto
   hexadecimal** em cada leitura/escrita de socket
   (`__atom_tcp_try_read_hex`, `__atom_tcp_write_hex`, `__atom_io_work`).
   A cada request há duas conversões (ler o pedido e escrever a resposta).
3. O resto é o **interpretador**: em código comum (strings, objetos, chamadas
   de função) o ATOM ficou ~50× a ~900× mais lento que o V8.

## Como o V8 resolve

Referências no repositório `v8/v8`:

- `docs/interpreter/interpreter-ignition.md` — Ignition (interpretador).
- `docs/runtime/hidden-classes-and-ics.md` — hidden classes (mapas) e inline caches.
- `docs/compiler/sparkplug/compiler-sparkplug.md` — Sparkplug (JIT baseline).
- `docs/runtime/tiering.md` — níveis de execução e OSR.
- `src/ic/ic.cc`, `src/ic/handler-configuration.h`, `src/ic/stub-cache.cc` — ICs.
- `libuv/libuv` — biblioteca em C de I/O assíncrono e event loop usada pelo Node.

### 1. Dispatch encadeado (Ignition)

O Ignition não usa um `switch` central por instrução. Cada bytecode handler é
um bloco de código nativo gerado uma vez; no fim ele lê o próximo opcode, olha
a tabela de handlers (num registrador dedicado) e salta direto para ele. O
estado quente (acumulador, ponteiro do bytecode, arquivo de registradores,
ponteiro da função, tabela de dispatch) fica em registradores da CPU enquanto
os handlers rodam.

Também usa um registro de acumulador (resultado implícito), bytecode compacto
de registradores e operands "wide" para funções grandes.

### 2. Inline caches e vetor de feedback

Cada call site de operação "com estado" (`LdaNamedProperty`,
`StaNamedProperty`, `Add`, `CallProperty`, comparações etc.) tem um slot no
`FeedbackVector` da função. O slot começa `UNINITIALIZED`; na primeira
execução o IC faz a busca completa, calcula um handler compacto ("ler o campo
no offset N") e grava `(mapa, handler)`.

Estados do slot:

| Estado | Conteúdo | Comportamento |
|---|---|---|
| MONOMORPHIC | 1 mapa + handler | compara `obj->mapa() == cached_map` e executa o handler (offset direto) |
| POLYMORPHIC | até 4 pares mapa/handler | pequena cadeia de comparações |
| MEGAMORPHIC | sentinela | consulta o `StubCache` global (tabelas hash por isolate) |

O handler mais comum cabe num inteiro (kind, offset, se é campo in-object,
se é double etc.). No JIT, o IC monomórfico vira `CheckMaps` + leitura direta
do campo.

Para acesso via protótipo existe um `validity_cell`: invalida todos os caches
que dependem do protótipo quando ele muda.

### 3. Feedback de tipos e níveis de execução

- **Ignition**: executa o bytecode e coleta feedback (mapas, tipos de operandos).
- **Sparkplug**: compila o bytecode para código nativo sem otimizar, usando o
  feedback para escolher stubs especializados.
- **Maglev / Turbofan**: otimizam com especulação de tipos, inlining, escape
  analysis; desotimizam se a especulação falhar.
- **OSR**: laços quentes são promovidos no meio da execução.
- Orçamento de interrupção (`UpdateInterruptBudget`) controla quando subir de
  nível.

### 4. I/O assíncrono: a libuv

O V8 só executa JavaScript. Quem faz I/O e controla o event loop no Node é a
libuv, uma biblioteca em C ([libuv/libuv](https://github.com/libuv/libuv)).

O que ela faz:

- Espera eventos do sistema operacional de forma bloqueante e eficiente:
  IOCP no Windows, epoll no Linux, kqueue no macOS. Acorda no instante em que
  um socket tem dados, uma conexão chega ou um timer vence.
- Cobre sockets TCP/UDP, pipes, timers, processos filhos, sinais e DNS.
- Joga operações bloqueantes do sistema (arquivos e DNS) num thread pool
  (4 threads por padrão).
- Entrega os eventos e chama os callbacks JS; as APIs do Node (`net`, `http`,
  `fs`) são uma camada JS/C++ em cima dela.

Divisão no Node: **V8 executa o JavaScript; libuv faz o I/O e o event loop.**

No ATOM esse papel é de `event_loop.rs` + `atom_node`, mas com duas diferenças:

- **Polling em vez de espera.** O loop pergunta aos sockets a cada iteração e
  dorme `1 ms` (que no Windows vira ~11–15 ms). A libuv dorme até o evento
  chegar.
- **Hex no caminho.** Os dados cruzam a fronteira JS/Rust como texto
  hexadecimal.

A libuv não explica a diferença inteira. Medido com o mesmo cliente
(`net.Socket` keep-alive, `GET /`): Node TCP puro 24.232 req/s vs ATOM TCP puro
295 req/s; Node HTTP puro 20.342 vs ATOM 119; Node+Express 14.354 vs ATOM ~80.
A maior parte da diferença é o interpretador (e o hex); o polling pesa
principalmente na latência quando ocioso.

## Comparação com o ATOM

O que já temos:

- Bytecode com registradores e acumulador (`crates/atom_bytecode`,
  `crates/atom_interp`).
- JIT baseline em `crates/atom_jit` (Cranelift): funções inteiras com
  argumentos inteiros, OSR, desotimização, cache monomórfico de chamada
  inline (2 slots por ponto de chamada).
- Shapes (hidden classes) em `crates/atom_objects/src/shape.rs`, agora em
  cadeia de deltas com índice sob demanda (corrigiu o consumo de ~1 GB ao
  carregar o Express: caiu para ~21 MB).
- Profiler leve (`crates/atom_interp/src/profile.rs`).

O que falta em relação ao que medimos ser o gargalo:

1. **Hex nos sockets.** No JS do módulo `net`/`http`
   (`crates/atom_node/src/nd10_13_net_http.rs`) cada leitura faz
   `Buffer.from(hex, "hex")` e cada escrita faz `toString("hex")`, passando
   texto entre JS e Rust. Isso custa ~0,76 ms por conversão de 70 bytes.
2. **Sem inline cache de propriedades.** `object_get`/`object_set` chamam
   `shapes.find` a cada acesso; com as shapes em cadeia, a busca percorre
   deltas. O Express acessa propriedades em toda request.
3. **Loop do interpretador pesado.** Em `crates/atom_interp/src/interp.rs`,
   `run_loop` decodifica a instrução, chama `execute` e faz um `match op`
   central; cada instrução lê/escreve a pilha de frames e devolve `Result`.
4. **JIT só cobre inteiros.** O código do Express usa strings, objetos,
   arrays e chamadas de método → tudo cai no interpretador.
5. **Event loop sem espera em eventos do sistema.** Hoje `event_loop.rs` faz
   polling com `sleep(1 ms)`; a libuv dorme em IOCP/epoll/kqueue e acorda no
   evento.

## Plano proposto (ordem de custo/benefício)

### ~~Fase 1 — Remover o hex dos sockets (ganho imediato)~~ — concluída em 28/12/2026

- Expor leitura/escrita de bytes entre Rust e JS sem string hexadecimal
  (ex.: array de bytes ou buffer direto).
- Critério de aceite: o TCP puro do ATOM deve passar dos atuais ~295 req/s
  para milhares de req/s (medir antes e depois com o mesmo cliente).

Resultado (mesmo cliente, `GET /`, 3 s por nível):

| Cenário | Antes | Depois |
|---|---:|---:|
| ATOM TCP puro, 1 conexão | 295 req/s (3,39 ms) | 1.329 req/s (0,75 ms) |
| ATOM TCP puro, 10 conexões | 300 req/s | 1.503 req/s |
| ATOM HTTP puro, 1 conexão | 119 req/s (8,40 ms) | 303 req/s (3,29 ms) |
| ATOM + Express, 1 conexão | ~80 req/s (~12 ms) | 200 req/s (5,00 ms) |

O hex saiu do caminho de sockets: `__atom_tcp_try_read_bytes` e
`__atom_tcp_read_bytes` devolvem array de bytes; `__atom_tcp_write_utf8` e
`__atom_tcp_write_bytes` recebem string UTF-8 ou array de bytes. O
construtor do `Buffer` passou a preencher os indices num laco so (sem
`Array.from` com callback por byte).

O critério de "milhares" ficou parcialmente atendido (~1,5 mil req/s no TCP
puro); o custo restante por request (~0,75 ms no TCP puro, 5 ms no Express)
já é do interpretador. Testes de `atom_node`: 14/14 passaram.

### ~~Fase 2 — Inline cache de propriedades~~ — concluída em 28/12/2026

- Um vetor de feedback por função, um slot por instrução de acesso a
  propriedade (`GetProp`/`SetProp`).
- Slot guarda `(ShapeId, slot)`; no hit, comparar `obj.shape == cached_shape`
  e ler direto `values[slot]`, sem `PropertyKey` nem busca. Em miss, busca
  normal e atualiza o slot (monomórfico; polimórfico até 4 e depois cai para
  a busca genérica).
- Critério de aceite: medir req/s no Express e microbenchmark de acesso a
  propriedade antes e depois.

O interpretador agora consulta os slots de feedback já emitidos pelo
compilador e usa cache monomórfico/polimórfico de até quatro shapes em
`GetProp`/`SetProp`. Hits em objetos comuns e named properties de arrays leem
ou escrevem o slot diretamente, sem criar `PropertyKey`; shapes com
acessores, propriedades herdadas, builtins e misses continuam pelo caminho
genérico. Escritas diretas usam a barreira do GC. A atribuição em uma
propriedade de dados própria também passou a prevalecer sobre setter herdado,
como exige a semântica de propriedades do JavaScript.

Resultados (`property.ts`, 1 milhão de pares leitura/escrita; release, JIT
habilitado por configuração):

| Build | Amostras | Mediana |
|---|---|---:|
| `origin/main` sem IC | 2.165, 2.199, 2.176, 2.181, 2.307 ms | 2.181 ms |
| IC de propriedades | 878, 755, 749, 770, 741 ms | 755 ms |

O microbenchmark reduziu o tempo em ~65% (2,9×). Express `GET /ping` no
harness Node com keep-alive mediu 151 req/s (1 conexão) e 154 req/s (10) no
ATOM; Node mediu 6.602 e 16.673 req/s. Essa medição não é diretamente
comparável aos números históricos da proposta; o throughput do ATOM segue
próximo ao teste anterior, indicando que o caminho Express ainda é dominado
por operações não compiladas pelo JIT. Testes: `atom_interp` 36 + 7 testes
de expressão, `atom_objects` 14; release build concluído.

### ~~Fase 3 — Enxugar o laço do interpretador~~ — concluída em 28/12/2026

- Estado em variáveis locais (pilha, frame, bytecode) em vez de acessos à
  estrutura a cada instrução; evitar `Result`/alocações no caminho quente.
- Manter o `match` central, mas deixar o compilador gerar tabela de saltos e
  reduzir checagens por instrução.
- Critério de aceite: microbenchmarks (`arith`, `obj`, `str`, `fn`) e req/s.

O que mudou:

- `PropertyKey` agora guarda `Rc<[u16]>`: clonar chave não aloca
  (`crates/atom_objects/src/key.rs`).
- `StringInterner::intern_units` consulta o mapa antes de copiar a string
  (antes alocava um `Vec<u16>` a cada `LoadConst` de string em hit).
- `VmStack` tem pool de frames (até 32): `push_call`/`push` reutilizam
  slots já registrados no `RootSet`; `finish_frame` e o desenrolar de
  exceções reciclam o frame em vez de liberar e realocar.
- OSR: alvo já desabilitado fica num cache de 1 entrada (`osr_quiet`), sem
  `HashMap` nem clone de `Rc` a cada salto de retorno.
- JIT: `compiled_for` tem cache do último resultado; registradores do JIT
  ficam num array da pilha para funções com até 32 registradores.
- `Op::LoadConst` não clona mais `Rc<FunctionInfo>` (empréstimo disjunto de
  `stack` e `runtime`); `LoadReg`/`StoreReg`/`LoadThis`/`LoadNewTarget` usam
  o frame direto.
- Chamada JS tem caminho rápido: o mapa `runtime.functions` é consultado
  direto em `call_value`/`invoke_callable` (1 hash em vez de 3 buscas de
  propriedade oculta); `Op::Call` usa buffer da pilha nativa para até 8
  argumentos; `roots.pin` só é feito para valores de heap (sem pin/drop de
  `undefined` e de retornos imediatos).
- `#[inline]` em `execute`, `binary_op`, `jump`, `acc`/`set_acc`/`frame`.
- `proto` virou chave pré-internada em `Runtime.hidden_keys` (cada `{}`/`[]`
  não aloca mais `PropertyKey` para a propriedade oculta).

Resultados (mesmos scripts; 100k iterações, 500k chamadas em `fn`):

| Teste | Antes | Depois | Node padrão | Node `--jitless` |
|---|---:|---:|---:|---:|
| `arith` (1M, JIT OSR) | 6 ms | 6 ms | 1 ms | 21 ms |
| `obj` | 456 ms | 422 ms | 4 ms | 8 ms |
| `obj_empty` | 104 ms | 70 ms | — | 2 ms |
| `str` | 132 ms | 123 ms | 6 ms | 7 ms |
| `str_cat` | 81 ms | 57 ms | — | 1 ms |
| `fn` | 568 ms | 345 ms | 2 ms | 17 ms |
| `fn_empty` | 569 ms | 350 ms | — | 15 ms |

Req/s (mesmo cliente `net.Socket`, 1 conexão, `GET /`):

| Cenário | Antes | Depois |
|---|---:|---:|
| ATOM HTTP puro | 312 req/s (3,21 ms) | 340 req/s (2,94 ms) |
| ATOM + Express | ~200 req/s | 220 req/s (4,54 ms) |

Node HTTP puro com o mesmo cliente: 64.197 req/s. O Node `--jitless`
(Ignition, sem JIT) ainda é 7× a 25× mais rápido nos microbenchmarks. O
ganho maior ficou em chamadas de função (−39%); o laço em si ainda custa
~35–45 ns por instrução (o interpretador não usa dispatch encadeado).
Testes: `atom_objects` 14, `atom_bytecode` 5, `atom_interp` 40, `atom_vm` 11,
`atom_runtime` 7, `atom_node` 14 — todos passaram.

### ~~Fase 4 — Estender o JIT com feedback~~ — concluída em 28/12/2026

- `GetProp`/`SetProp` no código nativo consultam o feedback de shape já
  aquecido; miss, mudança de shape/tipo e accessors saem para o interpretador.
- `Add` concatena strings primitivas por helper de runtime, com os operandos
  enraizados durante a alocação.
- `Call` aceita argumentos `int32`; chamadas diretas elegíveis usam cache
  monomórfico e chamadas que retornam outro tipo retomam no bytecode seguinte.
  Esse deopt pós-chamada preserva o `Value` retornado e não repete efeitos
  colaterais.
- Testes focalizados validam execução nativa, leitura/escrita de propriedades,
  alteração de shape/tipo, concatenação e chamada com efeito executada uma só
  vez. Suítes `atom_jit` (17), `atom_interp` (40 + 7 expressões) e
  `atom_objects` (14) passaram.

Resultado da matriz (release, harness keep-alive comum, aquecimento, 3
amostras de 3 s; latência p50/p95 em ms, mediana das amostras):

| Servidor | Runtime | 1 conexão: req/s; p50/p95 | 10 conexões: req/s; p50/p95 |
|---|---|---:|---:|
| TCP puro | Node | 22.414; 0,044/0,079 | 72.586; 0,130/0,205 |
| TCP puro | ATOM | 4.055; 0,234/0,332 | 6.056; 1,562/2,446 |
| HTTP puro | Node | 9.023; 0,100/0,161 | 16.802; 0,539/0,822 |
| HTTP puro | ATOM | 288; 3,584/4,427 | 299; 33,035/34,337 |
| Express | Node | 7.461; 0,120/0,189 | 17.038; 0,522/0,851 |
| Express | ATOM | 156; 6,082/8,906 | 160; 36,144/62,602 |

O TCP puro do ATOM chegou a aproximadamente **4,1 mil respostas/s** com um
cliente e **6,1 mil respostas/s** com dez. Na rodada correspondente, isso é
18% e 8% do throughput do Node. HTTP e Express ainda ficam limitados pelo
custo de CPU do runtime; esta medição é a baseline a repetir após a Fase 5.
Comparada ao benchmark anterior do mesmo harness, executado com a Fase 4
parcial, a versão final mediu 4.055/6.056 req/s TCP, 288/299 HTTP e 156/160
Express (antes: 3.346/4.893, 240/245 e 139/134, respectivamente). Variação
de uma rodada não deve ser interpretada como ganho isolado de cada operação.

### Fase 5 — Espera por readiness TCP — concluída

- `mio::Poll` aguarda readiness de listeners e streams TCP; os callbacks JS
  continuam fazendo accept, leitura e escrita não bloqueantes.
- O event loop limita a espera a 50 ms, reduz pelo prazo do próximo timer e
  não bloqueia antes de a primeira rodada identificar handles de I/O ativos.
- Testes cobrem despertar com conexão/dados já disponíveis, fechamento dos
  handles, e limite do timeout pelo próximo timer.
- Suítes passaram: `atom_node` (15), `atom_runtime` (8), `atom_interp` (40 +
  7 expressões), `atom_jit` (17) e `atom_objects` (14).
- Build de release: `cargo build --release -p atom_cli` passou.
- Idle: servidor TCP ATOM permaneceu sem tráfego por 1,518 s com 0 ms de CPU
  reportada pelo processo (resolução do contador), fechou pelo timer e saiu
  com código 0.

Resultado da matriz (release, mesmo harness keep-alive, aquecimento e 3
amostras de 3 s; latência p50/p95 em ms, mediana das amostras):

| Servidor | Runtime | 1 conexão: req/s; p50/p95 | 10 conexões: req/s; p50/p95 |
|---|---|---:|---:|
| TCP puro | Node | 24.368; 0,039/0,077 | 72.039; 0,130/0,228 |
| TCP puro | ATOM | 3.936; 0,217/0,320 | 5.851; 1,571/2,796 |
| HTTP puro | Node | 8.445; 0,099/0,172 | 16.595; 0,533/0,922 |
| HTTP puro | ATOM | 289; 3,271/4,667 | 293; 32,789/38,586 |
| Express | Node | 6.947; 0,122/0,207 | 15.580; 0,544/0,923 |
| Express | ATOM | 151; 6,180/7,934 | 151; 38,952/66,880 |

Contra a medição de Fase 4, o throughput ATOM variou −3%/−3% no TCP,
praticamente estável/−2% no HTTP e −3%/−6% no Express (1/10 conexões).
Isso não demonstra ganho de throughput; as diferenças são pequenas e não
isolam causalidade. O ganho validado nesta fase é a ociosidade: readiness
acorda o poller sem varredura contínua, e timers continuam limitando o tempo
de espera.

Escopo desta entrega: TCP readiness. Ainda não foram migrados UDP, DNS ou
operações de arquivos para o modelo assíncrono; connect TCP continua síncrono
e, após acordar, o callback JS ainda percorre os handles ativos em vez de
despachar diretamente pelos tokens de readiness.

### Profiling após a Fase 5 (29/12/2026, `target\release\atom.exe`)

Medição isolada por etapa (`GET /`, keep-alive, ~60 bytes):

| Etapa | Tempo médio / req | Observação |
|---|---:|---|
| Loop completo `http.createServer` | **3.354 µs** (3,35 ms) | ~298 req/s |
| Ida e volta de `Buffer` (`new Buffer` + `Buffer.concat` + `toString('utf8')`) | **2.532 µs** (2,53 ms) | **75%** do HTTP puro; `Buffer` hoje é objeto JS byte a byte |
| `new IncomingMessage` + `new ServerResponse` + `res.end('ok')` | **218 µs** (0,22 ms) | Criação de objetos + headers + `__atom_http_date()` |
| Parse HTTP (`JSON.parse(__atom_http_try_parse(...))`) | **24 µs** (0,024 ms) | Chamado 2× por request (segunda vez com buffer vazio) |
| `express` (`app(req, res)` com `res.send('Hello World')`) | **1.609 µs** (1,61 ms) | Limitado pelo interpretador (JIT atual só cobre `int32`) |

### ~~Fase 6 — `Buffer` nativo em Rust + caminho rápido no HTTP~~ — concluída em 29/12/2026

- `Buffer` migrado para `NativeBufferData` (`BuiltinPayload` com `Vec<u8>`) em `crates/atom_node/src/native_buffer.rs`, com acesso indexado direto (`supports_indexed`, `indexed_get`, `indexed_write`, `write_bytes_at`) e operações nativas (`alloc`, `from`, `concat`, `toString`, `slice`/`subarray`) em Rust.
- `NetSocket` agora lê e escreve `Buffer` nativo direto (`__atom_tcp_try_read_buf` e `__atom_tcp_write_bytes` sem array JS intermediário).
- `http.createServer` agora evita `Buffer.concat` quando o buffer acumulado está vazio, pula o parser quando o buffer está vazio, parseia direto para objeto JS em Rust (`__atom_http_try_parse_buf`, sem `JSON.parse` nem `toString('utf8')`) e faz cache de 1 segundo em `__atom_http_date()`.

Resultados (release `target\release\atom.exe`, `GET /` keep-alive):

| Métrica | Antes | Depois (Fase 6) | Ganho |
|---|---:|---:|---:|
| `buffer_roundtrip` (`new Buffer` + `concat` + `toString`) | 2.531,7 µs | **55,9 µs** | **45,3×** |
| HTTP puro (`http.createServer`) | 3.354,1 µs (**298 req/s**) | **516,9 µs (1.935 req/s)** | **6,5×** |
| Express (`app.route('/').get(...)`) | ~6.180 µs (~151 req/s) | **1.899,5 µs (526 req/s)** | **3,5×** |

Testes: `atom_cli` (7), `atom_node` (15), `atom_runtime` (8) — todos passaram. Dos 1.899,5 µs restantes no Express, ~1.609 µs (~85%) estão no interpretador dentro de `app(req, res)` (alvo da Fase 7).

### Fase 7 — JIT para `Value` genérico (objetos, strings e chamadas JS) *(maior ganho de teto)*

- Estender `crates/atom_jit` para operar com `Value` NaN-boxed completo em `GetProp`, `SetProp` e `Call` (sem restringir o resultado/argumentos a `int32`), além de alocação rápida de objetos/arrays e operações de string.
- Sem essa fase, o Express fica limitado nos ~1,61 ms de CPU do interpretador (~620 req/s de teto mesmo com I/O e `Buffer` em 0 ms).
- Critério de aceite: reduzir o tempo de `app(req, res)` de ~1,61 ms para fração de milissegundo, levando Express e HTTP para a faixa de milhares / 10k+ req/s.

#### Andamento (implementação parcial)

- A entrada do JIT especializa argumentos `int32`, booleanos e `Value`; há
  suporte a constantes string, truthiness genérica, igualdade estrita, e
  `GetProp`/`SetProp` com feedback aquecido para valores de heap.
- Chamadas genéricas a helpers nativos/host aceitam argumentos `Value` e
  retornos genéricos, incluindo objetos, mantendo os resultados enraizados
  durante a execução nativa. Chamadas cujo alvo é JavaScript usam o helper do
  runtime e executam os frames aninhados no interpretador enquanto o caller
  nativo está ativo; compilação JIT dos frames aninhados ainda está pendente.
- A análise de tipos também foi endurecida para conferir os dois operandos
  antes de emitir aritmética/bitwise `int32`; operandos crus incompatíveis
  usam fallback, evitando interpretar bits de célula como inteiros.
- Validação: `cargo test -p atom_jit -p atom_interp -p atom_node -p atom_runtime -p atom_objects` passou (17 JIT, 45 interp + 7 expressões, 15 Node, 8 runtime, 14 objetos); `cargo build --release -p atom_cli` e o teste de fumaça `tests/compat/express.mjs` passaram.

Matriz de throughput do harness keep-alive (`throughput-bench.mjs`, release,
3 amostras de 3 s; p50/p95 em ms, mediana):

| Servidor | Runtime | 1 conexão: req/s; p50/p95 | 10 conexões: req/s; p50/p95 |
|---|---|---:|---:|
| TCP puro | Node | 23.105; 0,040/0,081 | 74.514; 0,126/0,187 |
| TCP puro | ATOM | 4.799; 0,180/0,256 | 7.634; 1,137/2,379 |
| HTTP puro | Node | 8.217; 0,102/0,176 | 16.498; 0,524/0,874 |
| HTTP puro | ATOM | 1.582; 0,574/1,324 | 1.698; 4,847/7,568 |
| Express | Node | 6.662; 0,130/0,217 | 16.220; 0,530/0,900 |
| Express | ATOM | 307; 2,932/4,907 | 311; 29,183/33,056 |

O benchmark confirma que Express inicia e responde com o JIT habilitado, mas
os resultados ainda não atingem o critério da fase. O endpoint `/ping` deste
harness não é diretamente comparável ao perfil isolado `app(req, res)` acima;
é necessário otimizar e medir o caminho JS de forma comparável antes de
considerar a Fase 7 concluída.

### Fase 8 — Despacho direto por token no `mio::Poll` e enxugamento do fallback

- Em `NetServer`/`__atom_poll_io`, retornar apenas os `sock_id` prontos no `mio::Poll` em vez de varrer todo `globalThis.__atom_active_sockets` a cada iteração.
- Reduzir overhead de instruções no loop de fallback do interpretador para código frio/não-JIT.

> Nota de direção (29/12/2026): **não** será embutido outro motor JS (como V8 / `rusty_v8`, QuickJS ou JSC). Todas as melhorias de desempenho serão feitas no próprio motor e runtime do ATOM.

## Estado atual do código (fora do escopo das fases)

- `atom app --terminal ./dist`: gera executável console autocontido; lê
  `main` ou `module` do `package.json`; segue limitado pelo runtime.
- Shapes em cadeia: memória do `api.exe` caiu de ~1.022 MB para ~23,5 MB;
  `require("express")` de ~940 MB para ~21 MB.
- A Fase 5 valida ociosidade próxima de zero em servidor TCP sem tráfego;
  os benchmarks de throughput seguem limitados principalmente pelo custo de
  CPU do runtime, sem ganho mensurável nesta rodada.
- Medições feitas em 28/12/2026; servidores e arquivos temporários de teste
  foram removidos.
