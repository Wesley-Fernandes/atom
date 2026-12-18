# Harness do test262

## Função

Executa testes do submódulo `tests/test262` e mantém uma allowlist de testes
aprovados por motor (`allow-<engine>.txt`). Hoje o único motor é `node`, usado
para validar o próprio harness; o adaptador do ATOM entra quando a CLI executar JS.

## Uso

```powershell
cargo xtask t262 language/literals/boolean
cargo xtask t262 language/literals/boolean --update-allowlist
cargo xtask t262 language/literals/boolean --engine node
cargo xtask test --all
```

O filtro casa por prefixo de caminho relativo a `tests/test262/test/` (pasta ou
arquivo `.js`), sem confundir `language/...` com `annexB/language/...`.
`tests/map.toml` lista as pastas usadas por `test --all` e `test --changed`.

## Como funciona

- `xtask/src/t262/meta.rs` lê o frontmatter YAML (`includes`, `flags`, `features`,
  `negative`).
- `xtask/src/t262/node_runner.mjs` (embutido no binário) executa cada variante:
  sloppy, strict, onlyStrict, noStrict, raw, raw+module, module, `async`/`$DONE`,
  `includes`, `$262`, e confere erros negativos de parse/resolution/runtime.
- `tests/t262/allow-node.txt` guarda os caminhos aprovados. **A lista só cresce:**
  `--update-allowlist` apenas adiciona testes que passaram e não altera o arquivo
  se algum teste já aprovado regredir. Sem a flag, regressões falham; falhas de
  testes ainda não aprovados são reportadas mas não bloqueiam.
- São pulados: flag `CanBlockIsFalse`, feature `IsHTMLDDA`, feature
  `source-phase-imports` (não suportada pelo linker Node) e, no motor `node`,
  feature `tail-call-optimization` (V8 não implementa TCO).

## Invariantes

- Nunca rodar o test262 inteiro localmente; só filtros/pastas pequenas e o que
  está em `tests/map.toml`.
- Falha de teste aprovado é regressão e deve ser corrigida, não removida da lista.
- O log de apoio fica em `target/xtask/t262-*` / `target/xtask/t262-jobs/`.
