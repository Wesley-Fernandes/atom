# ATOM

Motor JavaScript/TypeScript próprio em Rust, com runtime compatível com Node.js 26 LTS. Sem V8 e sem JavaScriptCore.

## Documentação

- `docs/AGENTS.MD` — regras de trabalho e do motor.
- `docs/ATOM_ROADMAP.MD` — visão geral, marcos e índice das fases.
- `docs/tasks/` — tarefas divididas por fase.
- `docs/adr/` — decisões de arquitetura.
- `docs/STATUS.md` — estado atual do projeto.
- [GitHub Project ATOM](https://github.com/Wesley-Fernandes/atom/projects) — pendências e progresso das 95 tarefas (Status e Fase).

## Comandos

```powershell
cargo xtask check
cargo xtask test <crate> [nome]
cargo xtask test --changed
cargo xtask test --all
cargo xtask lint
cargo xtask t262 <filtro>
cargo xtask bench <nome>
cargo xtask project sync
```

## Estrutura

- `crates/` — crates do motor (`atom_value`, `atom_gc`, `atom_objects`, ...).
- `xtask/` — automação do projeto, sem bash nem make.
- `js/node/` — módulos `node:*` em JS/TS.
- `tests/` — fixtures, `map.toml` e submódulos de teste (`test262`, `node`).
- `bench/` — benchmarks e baselines.
- `docs/` — status, ADRs e tarefas.


`npx serve . -l 7777` — para rodar o client que mostra as atualizações em tempo real.