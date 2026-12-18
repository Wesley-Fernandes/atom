# Fase 5 — Runtime

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

- [ ] **RT-01** API pública do `atom_vm` (contexto, funções nativas, erros)
  - Dep: BC-06, STD-01 · Pronto: exemplo em Rust
- [ ] **RT-02** Event loop com as fases do Node, mais threadpool
  - Dep: RT-01 · Pronto: testes de ordem por fase
- [ ] **RT-03** `nextTick`, timers, `setImmediate`
  - Dep: RT-02, BC-10 · Pronto: saída idêntica à do Node
- [ ] **RT-04** Loader ESM com `oxc_resolver`
  - Dep: RT-01, BC-11, FE-04 · Pronto: `.ts` importa `.js`
- [ ] **RT-05** CommonJS e interop com ESM
  - Dep: RT-04, BC-12 · Pronto: caminhos com letra de unidade e `\`
- [ ] **RT-06** CLI: `atom arquivo.ts`, `-e`, `-p`, REPL
  - Dep: RT-03, RT-05 · Pronto: **M3**
- [ ] **RT-07** Cache de bytecode em disco
  - Dep: RT-06 · Pronto: startup medido; cache inválido descartado
- [ ] **RT-08** Rodar sem extensão: `atom index`
  - Dep: RT-06 · Pronto: atende às regras abaixo
  - Ordem: `.ts`, `.tsx`, `.mts`, `.cts`, `.js`, `.jsx`, `.mjs`, `.cjs`; depois a pasta `index/`. `.d.ts` nunca é executado
  - Vale para a entrada e para imports relativos do projeto. Em `node_modules` vale a regra do Node
  - Subcomando tem prioridade: `atom watch` é o comando, `atom ./watch` roda o arquivo `watch`
- [ ] **RT-09** `atom watch index`: reinício automático
  - Dep: RT-08 · Pronto: alterar uma dependência reinicia; erro de sintaxe não encerra o watch; a porta do servidor é liberada
  - Um processo supervisor roda o app em um processo filho (Job Object no Windows, para encerrar a árvore toda)
  - Observa só os módulos carregados e os `--env-file`, fora de `node_modules`, com debounce
  - Criar um `index.ts` ao lado do `index.js` em execução troca a entrada
- [ ] **RT-10** `atom watch --hot index`: recarregar módulos sem perder o estado
  - Dep: RT-09 · Pronto: `globalThis` e o servidor continuam; timers e listeners antigos não se duplicam
