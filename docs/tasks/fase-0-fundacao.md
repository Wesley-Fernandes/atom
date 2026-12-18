# Fase 0 — Fundação

Voltar ao índice: [ATOM_ROADMAP.MD](../ATOM_ROADMAP.MD).

- [x] **F-01** Preparar o Windows: rustup `msvc`, C++ Build Tools, `git config core.longpaths true`, Node 26
  - Dep: nada · Pronto: `cargo run` de um hello world
- [x] **F-02** Workspace com os crates vazios
  - Dep: F-01 · Pronto: `cargo check --workspace`
- [x] **F-03** `.gitattributes` (`eol=lf`), `.gitignore`, `.ignore`
  - Dep: F-02 · Pronto: `rg` ignora `target/` e os submódulos
- [x] **F-04** `cargo xtask check|test|lint|t262|bench`, sem bash nem make
  - Dep: F-02 · Pronto: roda no PowerShell, mostrando resumo e 5 primeiras falhas
- [x] **F-05** CI em Windows e Linux
  - Dep: F-04 · Pronto: erro proposital quebra o CI
- [x] **F-06** Harness do test262 com lista de testes que passam (a lista só cresce)
  - Dep: F-04 · Pronto: validado usando o `node` como motor
- [x] **F-07** Benchmarks: startup, richards, deltablue, raytrace, splay, navier-stokes
  - Dep: F-04 · Pronto: baseline de `node`, `node --jitless` e Bun
- [x] **F-08** Dividir este arquivo em `docs/tasks/` e criar `STATUS.md`
  - Dep: F-02 · Pronto: uma fase por arquivo
- [x] **F-09** ADRs: valores, GC, bytecode, frames, JIT
  - Dep: F-02 · Pronto: 5 decisões escritas e revisadas. Frames já preveem JIT e desotimização
- [x] **F-10** Testes seletivos: por nome, por crate e `--changed` (seção 4)
  - Dep: F-04, F-06 · Pronto: mudar `atom_node` não roda os testes do motor; mudar `atom_gc` roda também quem depende dele
