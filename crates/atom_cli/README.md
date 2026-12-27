# atom_cli

## Função

Binário `atom` do ATOM: execução de arquivos `.ts`/`.js`, `-e`, `-p`, REPL (RT-06), resolução sem extensão (RT-08), `atom watch` (RT-09) e `atom watch --hot` (RT-10).

## Ajuda

Execute `atom help`, `atom -h` ou `atom --help` para listar os comandos e opções
disponíveis.

## API

Ainda sem API pública; será definida na RT-06.

## Invariantes

- Entrada do usuário nunca pode causar panic ou estouro da pilha nativa.
- Usa `atom_runtime` e `atom_vm`; não acessa o interior do motor.
- Resolve caminhos no Windows (letra de unidade e `\`) sem assumir bash ou make.
- Subcomandos têm prioridade sobre arquivos homônimos (`atom watch` versus `atom ./watch`).
- `unsafe` não é permitido neste crate.
