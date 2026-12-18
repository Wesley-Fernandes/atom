# tests/fixtures/parser

Fixtures do front-end (`atom_parser`), mapeadas em `tests/map.toml`:

- `script.js`: script clássico válido (função, arrow, `for..of`, template).
- `module.mjs`: módulo ES válido com `import`, `export` nomeado e `export default`.
- `error-location.js`: erro na linha 3, coluna 7 (o emoji na linha 2 garante
  contagem em bytes UTF-8 no offset e em unidades UTF-16 na coluna).
