# ADR 0004 — Frames de execução unificados, prontos para JIT e desotimização

- Status: aceita
- Data: 2026-12-17
- Tarefas relacionadas: BC-02, BC-05, BC-06, BC-11, OPT-05, OPT-07, OPT-08

## Contexto

O interpretador (BC-02) não pode usar a pilha nativa do Rust para chamadas JS:
recursão infinita viraria estouro de pilha nativa, e a thread principal do
Windows tem cerca de 1 MB de pilha. O JIT baseline (OPT-05) precisa gerar
código nativo, coletar com GC preciso, andar em stack traces, entrar em laços
quentes via OSR (OPT-07) e desotimizar de volta ao interpretador (OPT-08). O
formato de frame precisa atender a todos esses consumidores desde o início.

## Decisão

1. **Toda chamada JS empilha um frame no `VmStack`.** O `VmStack` é uma pilha
   de slots `Value` pertencente à thread de execução (em chunks estáveis, sem
   realocação que invalide índices). Cada frame tem um cabeçalho com:
   - `caller: Option<FrameIndex>` e `FrameKind` (`Interpreter`, `BaselineJit`,
     `OptimizedJit`, `NativeBuiltin` quando aplicável);
   - `function` (referência ao objeto função), `bytecode`/`code` associado;
   - `env`/contexto léxico e `this`/new.target quando aplicável;
   - `argc` e quantidade de slots de registro/spill;
   - `pc`: deslocamento de bytecode para frames interpretados ou ponto de
     desotimização/retorno mapeado para bytecode no JIT;
   - `return_pc`/endereço de retorno lógico para chamadas JIT→JIT;
   - `safepoint`: índice do descritor de safepoint/stack map válido naquele pc.
2. **Registradores e spills são slots do frame.** Parâmetros, `this`,
   variáveis locais, temporários, spill slots do JIT e o acumulador lógico
   vivem em slots `Value` endereçados relativamente ao `FrameIndex`. A pilha
   nativa do Rust/nativa do JIT só transporta endereços e escalares; nenhum
   `Value` fica em registrador de máquina ou em variável Rust através de uma
   chamada que possa alocar ou executar JS. Antes de chamada runtime/helper,
   o JIT derrama valores vivos para slots descritos pelo stack map.
3. **GC não varre a pilha nativa.** As raízes são os ranges de slots dos
   frames vivos no `VmStack` (mais `HandleScope`/`RootSet`). Para frames JIT,
   o stack map do safepoint informa quais slots contêm `CellId`/`Value` e o
   tipo esperado; slots não descritos são ignorados. Como `Value` de heap usa
   `CellId` (ADR 0001), o GC não move endereços dentro dos slots, mas os
   descritores continuam obrigatórios para correção e para futura compactação.
4. **Chamadas entre frames.** O interpretador empilha frames e continua no
   mesmo loop Rust. O código JIT usa a mesma pilha lógica: uma chamada JS é
   uma transferência explícita que empilha um frame no `VmStack` (com endereço
   de retorno lógico), verifica o limite de pilha e salta para o entrypoint do
   código chamado; não há recursão da pilha nativa em chamadas JS. Helpers de
   runtime podem usar a pilha nativa normalmente, mas não reentram em JS sem
   passar por um frame lógico.
5. **Stack traces e unwinding JS.** `throw` percorre a cadeia `caller` de
   frames lógicos, coleta `pc`/spans e não usa exceções nativas para controle
   de fluxo JS. Unwind de código nativo (Windows x64/Linux) fica restrito a
   helpers Rust/panics internos e segue a convenção da ABI; código gerado
   registra unwind info conforme ADR 0005.
6. **OSR e desotimização.** Cada frame declara seu tipo e layout. OSR cria um
   frame otimizado a partir do frame interpretado no ponto de entrada OSR,
   convertendo slots conforme metadata do código. A desotimização reconstrói
   um frame interpretado equivalente (registradores, acumulador, `pc` de
   bytecode) a partir do frame otimizado e dos spills/stack map no safepoint;
   frames otimizados só podem ser desmontados em pontos de desotimização
   registrados. O `return` de um frame JIT devolve o resultado ao `caller`
   lógico, convertendo para frame interpretado quando necessário.
7. **Limites e diagnóstico.** O tamanho de cada frame é calculado pelo
   compilador/gerador de código e validado antes de empilhar. Ao exceder o
   limite configurável do `VmStack`, o motor lança `RangeError` antes de
   qualquer overflow nativo. Debugger e stack traces leem os mesmos
   descritores de frame.

## Invariantes

- Todo frame vivo tem um `FrameIndex` estável até ser desempilhado; nenhum
  ponteiro Rust para o interior de um frame sobrevive a push/pop/alocação.
- Todo slot lido pelo GC em um frame é descrito por mapa de frame/safepoint do
  `FrameKind` correspondente.
- Código JIT não pode manter `Value` fora de slots descritos ao cruzar um
  safepoint ou chamada runtime.
- Desotimização produz estado interpretável equivalente ao observável no ponto
  de bytecode; testes diferenciais (OPT-06/OPT-08) comparam interpretador, JIT
  e Node.
- Recursão JS infinita resulta em `RangeError`, nunca em estouro da pilha
  nativa.

## Consequências

- O layout é mais trabalhoso que frames nativos por função, mas unifica GC,
  stack traces, OSR e deopt e evita varredura conservadora.
- Chamadas JS empilhadas não consomem pilha nativa, o que resolve o limite de
  1 MB no Windows e permite limites de recursão configuráveis.
- O JIT precisa de um pequeno trampolim/entrypoint que respeite a ABI ao
  chamar helpers e converter para frames lógicos.

## Alternativas descartadas

- **Frames interpretados em Rust e JIT em pilha nativa:** exigiria dois
  formatos e conversão de estado em toda entrada/saída e deopt.
- **Pilha nativa para todas as chamadas JS:** simples com Cranelift, mas
  estoura a pilha nativa em recursão profunda e exige stack maps em toda a
  pilha nativa.
- **Desotimização por reexecução a partir do início da função:** viola
  semântica observável (efeitos colaterais já ocorridos).

## Revisão

Revisado contra `docs/AGENTS.MD`: frames preveem JIT e desotimização, GC
preciso sem varredura conservadora, recursão JS não estoura a pilha nativa e
desotimização será coberta por testes diferenciais.
