# tests/fixtures/parser

Fixtures do front-end (`atom_parser`), mapeadas em `tests/map.toml`:

- `script.js`: script clássico válido (função, arrow, `for..of`, template).
- `module.mjs`: módulo ES válido com `import`, `export` nomeado e `export default`.
- `error-location.js`: erro na linha 3, coluna 7 (o emoji na linha 2 garante
  contagem em bytes UTF-8 no offset e em unidades UTF-16 na coluna).
- `scope-basic.js` e `scope-basic.js.snap`: escopos de função, bloco, classe,
  bloco estático, método, arrow e catch; binding capturado e TDZ.
- `scope-module.mjs` e `scope-module.mjs.snap`: módulo strict com imports,
  exports, parâmetro default e arrow capturando bindings do módulo.
- `scope-tdz.js` e `scope-tdz.js.snap`: TDZ de `let`/`const`/`class`,
  parâmetro simples vs. não simples e catch simples vs. destructuring.
- `typescript.ts`, `typescript.js` e `typescript.js.map`: módulo TypeScript com
  `import type`, interface, type alias, enum, namespace, função e classe; saída
  esperada e source map v3 com `sourcesContent`.
- `tsx.tsx`, `tsx.js` e `tsx.js.map`: módulo TSX com interface, componente,
  fragmento e JSX; saída com `React.createElement`/`React.Fragment` e source map.
