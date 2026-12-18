# Fase 2 — Valores e memória

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

- [x] **MEM-01** `Value` de 64 bits com NaN-boxing
  - Dep: F-09 · Pronto: testes de propriedade e Miri
- [x] **MEM-02** Heap e alocação de células
  - Dep: MEM-01 · Pronto: alocação de milhões de células
- [x] **MEM-03** Handles e `HandleScope` (rooting preciso, pronto para GC que move)
  - Dep: MEM-02 · Pronto: a API impede ponteiro cru durante alocação
- [x] **MEM-04** GC mark-sweep com modo `ATOM_GC_STRESS=1` (coleta a cada alocação)
  - Dep: MEM-03 · Pronto: testes passam com stress ligado
- [x] **MEM-05** Strings Latin-1/UTF-16, ropes e internamento
  - Dep: MEM-04 · Pronto: surrogates isolados preservados
- [x] **MEM-06** Objetos com shapes (hidden classes)
  - Dep: MEM-05 · Pronto: ordem das propriedades conforme a especificação
- [x] **MEM-07** Arrays por tipo de elemento (int, double, genérico, com buracos)
  - Dep: MEM-06 · Pronto: transições testadas
