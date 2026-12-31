# Falhas conhecidas — suíte completa (v2)

Data: 2026-12-30
Commit: `3c91b92` (`v2(T0.4): registra linha de base`)

## Resultado da suíte completa

Comando: `cargo xtask test --all` (com o submódulo `tests/test262` inicializado em
`b990dfe909277708b896ad9cada0636db1c377f5`).

- `cargo test --workspace`: **265 passed, 0 failed, 0 ignored**.
- Test262 (pastas mapeadas em `tests/map.toml`, engine `node`): **242 testes,
  237 passed, 0 failed, 5 skipped**.
- Allowlist do Test262: **238 aprovados, 0 regressões, 0 falhas ainda não aprovadas**.
- Saída do comando: `EXIT=0`.

## Falhas conhecidas

Nenhuma falha de teste no código no commit medido.

## Observação de ambiente (submódulo ausente)

Na primeira execução, ainda sem o submódulo, `cargo test --workspace --no-fail-fast`
terminou com 1 falha:

- Teste: `atom_parser::early_error_tests::test262_negative_parse_cases_fail`
- Erro: `fixture do test262 ...\tests\test262\test\language\module-code\early-dup-lex.js: O sistema não pode encontrar o caminho especificado. (os error 3)`

Causa: `tests/test262` não estava inicializado no worktree. Depois de
`git submodule update --init --depth 1 tests/test262`, a suíte completa passou
como registrado acima; não é uma falha do código.
