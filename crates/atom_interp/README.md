# atom_interp

## Função

Interpretador de bytecode do ATOM (BC-02 em diante): loop com pilha própria, execução de instruções, chamadas, exceções e frames compatíveis com JIT e desotimização.

## API

Ainda sem API pública; será definida na BC-02.

## Invariantes

- O loop do interpretador nunca usa recursão do Rust para executar JavaScript.
- Recursão infinita de JavaScript vira erro, sem derrubar o processo.
- Não importa `atom_builtins`: a comunicação acontece por traits definidas em `atom_objects`.
- Revalida objetos e buffers após qualquer chamada que execute JS.
- `unsafe` não é permitido neste crate.
