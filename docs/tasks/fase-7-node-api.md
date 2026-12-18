# Fase 7 — Node-API

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

- [ ] **NA-01** Carregar `.node`: `atom.exe` exporta `napi_*` e trata o delay-load de `node.exe`
  - Dep: RT-05 · Pronto: addon mínimo carrega no Windows
- [ ] **NA-02** Valores, objetos, funções, erros
  - Dep: NA-01, STD-09 · Pronto: testes `js-native-api`
- [ ] **NA-03** References, finalizers, handle scopes
  - Dep: NA-02, STD-05 · Pronto: passa com GC stress
- [ ] **NA-04** Async work e threadsafe functions
  - Dep: NA-03, RT-02 · Pronto: testes `node-api`
- [ ] **NA-05** `sharp`, `bcrypt`, `lightningcss`
  - Dep: NA-04, ND-07 · Pronto: **M5**
