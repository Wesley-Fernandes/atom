# Fase 4 — Biblioteca padrão ECMAScript

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

- [ ] **STD-01** `Object`, `Function`, `Error`, `Symbol`, `globalThis`, `print`
  - Dep: BC-06 · Pronto: `sta.js` e `assert.js` do test262 carregam
- [ ] **STD-02** `Number`, `Math`, `BigInt`
  - Dep: STD-01 · Pronto: pasta correspondente do test262
- [ ] **STD-03** `String`
  - Dep: STD-01, MEM-05 · Pronto: semântica UTF-16
- [ ] **STD-04** `Array`
  - Dep: STD-01, MEM-07, BC-09 · Pronto: inclui `sort` estável
- [ ] **STD-05** `Map`, `Set`, `WeakMap`, `WeakRef`, `FinalizationRegistry`
  - Dep: STD-01, MEM-04 · Pronto: ephemerons testados com GC stress
- [ ] **STD-06** `RegExp`
  - Dep: STD-03 · Pronto: flags e grupos nomeados
- [ ] **STD-07** `JSON`
  - Dep: STD-04 · Pronto: test262 e benchmark
- [ ] **STD-08** `Date` e `Temporal`
  - Dep: STD-01 · Pronto: fusos no Windows corretos
- [ ] **STD-09** `ArrayBuffer`, TypedArrays, `DataView`, `Atomics`
  - Dep: STD-04 · Pronto: detach e resize seguros
- [ ] **STD-10** `Proxy` e `Reflect`
  - Dep: STD-04 · Pronto: invariantes da especificação
- [ ] **STD-11** `Intl`
  - Dep: STD-03, STD-08 · Pronto: subconjunto usado pelos pacotes-alvo
- [ ] **STD-12** Atacar falhas do test262 agrupadas por causa
  - Dep: STD-10, BC-11, BC-12 · Pronto: **M2**, depois subir para 95%
