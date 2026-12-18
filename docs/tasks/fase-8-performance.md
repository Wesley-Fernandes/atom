# Fase 8 — Performance

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

OPT-01 a OPT-04 podem começar junto com a Fase 6.

- [ ] **OPT-01** Contadores e profiling (`samply`)
  - Dep: BC-05, F-07 · Pronto: relatório de funções quentes
- [ ] **OPT-02** Inline caches de propriedades e chamadas
  - Dep: MEM-06, BC-07 · Pronto: ganho medido
- [ ] **OPT-03** Caminhos rápidos de inteiros e superinstruções
  - Dep: OPT-01 · Pronto: meta contra `node --jitless`
- [ ] **OPT-04** GC geracional com write barriers
  - Dep: MEM-07, OPT-01 · Pronto: `splay` melhora e GC stress passa
- [ ] **OPT-05** JIT baseline com Cranelift e stack maps
  - Dep: OPT-02, OPT-04 · Pronto: memória W^X, convenção de chamada e unwind do Windows x64; **M6**
- [ ] **OPT-06** Fuzzing diferencial: interpretador, JIT e Node
  - Dep: OPT-05 · Pronto: nenhuma divergência no CI noturno
- [ ] **OPT-07** On-stack replacement para laços quentes
  - Dep: OPT-05 · Pronto: ganho em laço longo
- [ ] **OPT-08** Desotimização
  - Dep: OPT-07 · Pronto: modo que força deopt passa nos testes
- [ ] **OPT-09** Camada otimizadora com especulação de tipos
  - Dep: OPT-06, OPT-08 · Pronto: ganho sobre o baseline
- [ ] **OPT-10** Inlining e escape analysis
  - Dep: OPT-09 · Pronto: benchmarks
- [ ] **OPT-11** Startup: builtins sob demanda e snapshot do heap
  - Dep: RT-06 · Pronto: startup menor que o do Node
