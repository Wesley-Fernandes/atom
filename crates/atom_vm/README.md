# atom_vm

## Função

Única porta de entrada do motor ATOM (RT-01): contexto de execução, registro de funções nativas, criação e propagação de erros, compilação e execução de scripts/módulos.

## API

`VmContext` (`new`, `host`/`host_mut`, `global`, `pin`, `register_global_fn`, `set_global`, `get_global`, `call`, `compile_script`, `compile_module`, `transpile_ts`, `run_compiled`, `eval_script`, `eval_expression`, `eval_module`, `drain_microtasks`, `format_value`), `VmError`, `run_script` e `eval_expression`.

## Invariantes

- O runtime não acessa o interior do motor: tudo passa por `atom_vm`.
- Qualquer chamada que execute JS pode alterar objetos e desanexar buffers: revalidar depois.
- Entrada do usuário nunca pode causar panic ou estouro da pilha nativa.
- `atom_vm` não é importado por `atom_interp`, `atom_builtins`, `atom_objects`, `atom_gc`, `atom_value`, `atom_bytecode`, `atom_compiler`, `atom_parser` nem `atom_jit`.
- `unsafe` não é permitido neste crate.
