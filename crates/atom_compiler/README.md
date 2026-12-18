# atom_compiler

## Função

Traduz a AST e a análise de escopo produzidas por `atom_parser` para o bytecode de `atom_bytecode`: literais, operadores, controle de fluxo, funções, closures, classes, módulos e async/await.

## API

Ainda sem API pública; será definida na BC-03.

## Invariantes

- O bytecode emitido é válido para o interpretador e para o JIT.
- Slots de feedback são reservados conforme o formato da BC-01.
- O compilador não importa `atom_interp`, `atom_builtins`, `atom_runtime` nem `atom_vm`.
- `unsafe` não é permitido neste crate.
