# atom_compiler

## Função

Traduz a AST e a análise de escopo produzidas por `atom_parser` para o bytecode
de `atom_bytecode`: literais, operadores, controle de fluxo, funções, closures,
classes, módulos e async/await.

## API

- `compile_script(source) -> Result<Rc<FunctionInfo>, CompileError>`: script
  clássico (`<global>`).
- `compile_module(source)`: módulo ES (`<module>`, com `ImportModule` e
  exportações).
- `compile_expression(source)`: compila exatamente uma expressão e devolve o
  bytecode que retorna seu valor.
- `compile_function_expression(source)`: alias de conveniência para testes/VM.
- `FnKind` (`Normal`, `Arrow`, `Method`, `Constructor`,
  `DerivedConstructor`), `CompileError` e `LineIndex`.

O bytecode emitido passa por `verify`; funções aninhadas usam
`CreateClosure` e fechamentos de ambiente. A semântica de execução é
completada nas tarefas BC-03 a BC-12.

## Invariantes

- O bytecode emitido é válido para o interpretador e para o JIT.
- Slots de feedback são reservados conforme o formato da BC-01.
- O compilador não importa `atom_interp`, `atom_builtins`, `atom_runtime` nem
  `atom_vm`.
- `unsafe` não é permitido neste crate.
