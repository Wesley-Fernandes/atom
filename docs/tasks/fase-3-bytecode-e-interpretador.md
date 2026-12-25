# Fase 3 — Bytecode e interpretador

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

Estado atual (2026-12-25): a Fase 3 está em andamento. A BC-01 foi concluída: o crate `atom_bytecode` tem o formato documentado em `README.md` (instruções com registradores e acumulador, operandos fixos, slots de feedback separados, tabela de exceções, posições de origem, `BytecodeBuilder`, disassembler e `verify`) e o crate `atom_compiler` emite bytecode válido para expressões, funções, classes e módulos simples, com 5 testes em cada crate. O loop do interpretador (`atom_interp`), o runtime (`atom_runtime`) e as tasks BC-02 a BC-12 ainda não foram implementados. Nenhuma task abaixo deve ser marcada como concluída antes de `cargo xtask check`, `lint` e `test --changed` passarem.

- [x] **BC-01** Instruções com registradores e acumulador, com slots de feedback; disassembler
  - Dep: F-09, MEM-01 · Pronto: formato documentado
- [ ] **BC-02** Loop do interpretador com pilha própria, sem recursão do Rust
  - Dep: BC-01, MEM-04 · Pronto: executa bytecode montado à mão
- [ ] **BC-03** Literais, operadores e coerções
  - Dep: BC-02, FE-02, MEM-05 · Pronto: resultados iguais aos do Node
- [ ] **BC-04** `if`, laços, `switch`, labels
  - Dep: BC-03 · Pronto: fixtures
- [ ] **BC-05** Funções, closures, `this`, `arguments`, default, rest, spread de chamada
  - Dep: BC-04, MEM-06 · Pronto: **M1**, com binário mínimo e `print` provisório; recursão infinita vira erro, sem derrubar o processo (a thread principal do Windows tem só 1 MB)
- [ ] **BC-06** `throw`, `try/catch/finally`, stack traces
  - Dep: BC-05 · Pronto: fluxo com `return` dentro de `finally`
- [ ] **BC-07** Protótipos, classes, campos privados, `super`
  - Dep: BC-06 · Pronto: `language/statements/class` avançando
- [ ] **BC-08** Destructuring de objetos, template literals, optional chaining
  - Dep: BC-06, MEM-07 · Pronto: fixtures e test262
- [ ] **BC-09** Iteradores, generators, destructuring e spread de arrays
  - Dep: BC-07, BC-08 · Pronto: `for-of`, `yield*`, fechamento de iterador
- [ ] **BC-10** Promises, `async/await`, fila de microtasks
  - Dep: BC-09, STD-01 · Pronto: ordem igual à do Node
- [ ] **BC-11** Módulos ES: ligação, ciclos, top-level await
  - Dep: BC-10 · Pronto: `language/module-code`
- [ ] **BC-12** Modo sloppy, `eval`, `Function`, `with`
  - Dep: BC-07 · Pronto: necessário para pacotes CommonJS
