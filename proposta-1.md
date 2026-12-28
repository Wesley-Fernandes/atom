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

### Fase 2 — Inline cache monomórfico de propriedades

- Um vetor de feedback por função, um slot por instrução de acesso a
  propriedade (`GetProp`/`SetProp`).
- Slot guarda `(ShapeId, slot)`; no hit, comparar `obj.shape == cached_shape`
  e ler direto `values[slot]`, sem `PropertyKey` nem busca. Em miss, busca
  normal e atualiza o slot (monomórfico; polimórfico até 4 e depois cai para
  a busca genérica).
- Critério de aceite: medir req/s no Express e microbenchmark de acesso a
  propriedade antes e depois.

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

### Fase 4 — Estender o JIT com feedback

- Usar o feedback dos ICs para compilar acessos a campo e depois strings e
  chamadas.
- Critério de aceite: comparar com Node nas mesmas cargas; desotimizar
  (deopt) quando o tipo mudar.

### Fase 5 — I/O no modelo da libuv (futura)

Faremos quando o custo do interpretador já tiver caído.

- Trocar polling + `sleep` por espera bloqueante em eventos do sistema
  (IOCP no Windows, epoll no Linux, kqueue no macOS), no modelo da libuv.
- Tirar o hex do caminho (já antecipado na Fase 1) e passar buffers sem cópia
  à JS.
- Arquivos e DNS no thread pool; callbacks entregues ao motor.
- Avaliar usar a libuv pronta (via FFI/crate) em vez de reimplementar.
- Critério de aceite: latência mínima em idle e req/s de TCP/HTTP puro
  comparados com o Node; CPU em ociosidade perto de zero.

### Alternativa para competir em prazo curto

Embutir um motor JS pronto (V8 via `rusty_v8`, QuickJS ou JavaScriptCore) no
lugar do interpretador, mantendo a API Node. Copiar o desenho do V8 inteiro
não é viável (milhões de linhas e anos de engenharia); usar os conceitos no
nosso runtime, sim.

## Estado atual do código (fora do escopo das fases)

- `atom app --terminal ./dist`: gera executável console autocontido; lê
  `main` ou `module` do `package.json`; segue limitado pelo runtime.
- Shapes em cadeia: memória do `api.exe` caiu de ~1.022 MB para ~23,5 MB;
  `require("express")` de ~940 MB para ~21 MB.
- Mudança no event loop: após processar I/O, cede a CPU em vez de dormir
  (`IO_SPIN_WINDOW` de 2 ms) para não pagar a resolução de ~11–15 ms do
  `sleep(1 ms)` no Windows. Sem ganho mensurável enquanto o custo por
  request é dominado pela CPU do interpretador; testes de `atom_runtime` e
  `atom_vm` passaram.
- Medições feitas em 28/12/2026; servidores e arquivos temporários de teste
  foram removidos.
