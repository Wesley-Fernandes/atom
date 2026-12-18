# xtask

## Função

Automação do projeto ATOM em Rust puro, sem bash nem make: `cargo xtask check|test|lint|t262|bench`. Roda no PowerShell do Windows e no Linux.

## API

- `cargo xtask check` — `cargo check --workspace --all-targets`.
- `cargo xtask test <crate> [nome]` — testa um crate (e opcionalmente filtra um teste).
- `cargo xtask test --changed` — crates alterados, dependentes transitivos e pastas do test262 ligadas em `tests/map.toml`.
- `cargo xtask test --all` — todos os crates do workspace e todas as pastas do test262 ligadas.
- `cargo xtask lint` — `cargo fmt --check` e `cargo clippy -D warnings`.
- `cargo xtask t262 <filtro> [--engine node] [--update-allowlist]` — harness do test262 (filtro por prefixo de caminho; allowlist em `tests/t262/allow-<engine>.txt`).
- `cargo xtask bench <nome|all> [--update-baseline]` — benchmarks contra `node`, `node --jitless` e `bun`.

## Invariantes

- Mostra resumo e no máximo as 5 primeiras falhas; o log completo fica em `target/xtask/`.
- Sem dependências externas: parsing de Cargo.toml e `tests/map.toml` é próprio.
- `unsafe` não é permitido neste crate.
- Comandos de teste nunca alteram a allowlist do test262 sem `--update-allowlist`, e ela só cresce.
