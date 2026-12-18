# ADR 0003 — Bytecode em registradores + acumulador com slots de feedback

- Status: aceita
- Data: 2026-12-17
- Tarefas relacionadas: BC-01, BC-02, BC-03, RT-07

## Contexto

O interpretador precisa executar JavaScript com semântica ECMAScript e servir
de alvo para o JIT baseline e o otimizador. As regras pedem: bytecode com
registradores e acumulador e slots de feedback (BC-01), loop do interpretador
com pilha própria sem recursão do Rust (BC-02), disassembler documentado e
cache em disco com invalidação segura (RT-07). O bytecode não pode conter
ponteiros nem `Value` solto.

## Decisão

1. **Modelo de registradores + acumulador.** Cada função tem um vetor de
   registradores locais (incluindo parâmetros, `this`, temporários e slots de
   contexto) e um acumulador implícito que recebe o resultado da maioria das
   operações. Operandos de registrador são índices `u16`; um prefixo `Wide`
   permite índices estendidos quando necessário. O acumulador reduz pressão
   de registradores e imita a forma como expressões são avaliadas.
2. **Instruções e constantes.** Instrução = opcode (`u8`) + operandos de
   tamanho fixo definido por tabela. O pool de constantes pertence à função
   compilada (`SharedFunctionInfo`) e guarda `Value` imutáveis rastreados pelo
   GC. Literais de string, números e funções aninhadas entram no pool.
3. **Feedback separado do código.** Cada ponto de operação que pode ser
   otimizado (propriedade, chamada, binop, comparação, iteração) tem um slot de
   feedback indexado em um vetor de feedback da instância da função. O vetor é
   mutável, é rastreado pelo GC e guarda formas/IC, contadores e mapas de tipos
   observados, nunca posições de bytecode mutáveis. O bytecode em si é
   imutável e compartilhável; o feedback fica por closure/instância para não
   misturar realms e facilitar o JIT.
4. **Tabelas laterais.** Posições de origem (`pc → span`), tabela de
   exceções (`try/catch/finally` e ranges), pontos de OSR e metadados de
   desotimização vivem em tabelas imutáveis da função, não dentro das
   instruções. `pc` é sempre um deslocamento em bytes; não se assume alinhamento.
5. **Pilha e chamadas.** O interpretador tem uma pilha de frames própria,
   gerida por um loop iterativo em Rust, sem recursão para chamadas JS.
   Instruções de chamada criam frames nessa pilha; `return` restaura o frame
   chamador. O frame layout é o da ADR 0004.
6. **Semântica explícita.** Instruções para coerções e operações especiais
   (`typeof`, `instanceof`, `in`, `ToPropertyKey`, `GetIterator`, operações de
   ambiente/contexto) deixam claro onde a especificação é aplicada. O
   compilador não esconde efeitos colaterais em bytecodes "mágicos".
7. **Cache em disco.** O formato serializado tem número mágico, versão do
   formato, versão/identidade do compilador e checksum do fonte e das opções;
   qualquer divergência descarta o cache e recompila. Bytecode carregado do
   disco é validado estruturalmente (tamanho, operandos, índices de pool,
   ranges de exceção) antes de executar.

## Invariantes

- Bytecode e tabelas laterais são imutáveis após a compilação; apenas slots de
  feedback mudam em tempo de execução.
- Todo `Value` no pool de constantes é raiz de GC enquanto a função estiver
  viva; slots de feedback que guardam formas/objetos usam write barrier.
- O disassembler imprime um formato textual estável e legível, usado em testes
  de snapshot e depuração.
- Nenhum bytecode realiza chamada JS recursiva em Rust; o limite de pilha é
  verificado ao empilhar frames e vira `RangeError` antes de estourar a pilha
  nativa.

## Consequências

- Registradores + acumulador dão bytecode compacto e próximo de uma máquina
  de registro, adequado ao Cranelift (ADR 0005).
- Feedback separado permite compartilhar bytecode cacheado sem compartilhar
  estado de IC entre realms/instâncias.
- Tabelas laterais simplificam stack traces, debugger e desotimização sem
  inchar cada instrução.

## Alternativas descartadas

- **Máquina de pilha pura:** mais simples de gerar, porém com mais instruções
  e menos adequada a JIT por registradores.
- **Ligar feedback dentro do fluxo de bytecode:** recarga e invalidação mais
  difíceis; separar vetor mantém o código imutável.
- **Árvore de AST como formato executável:** contraria BC-01/BC-02 e dificulta
  cache/otimização.

## Revisão

Revisado contra `docs/AGENTS.MD`: formato documentado, sem `Value`/ponteiro
solto no bytecode, feedback com write barrier, testes de disassembler e cache
invalidação previstos em BC-01/RT-07.
