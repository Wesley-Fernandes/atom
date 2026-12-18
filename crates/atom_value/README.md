# atom_value

## Função

Representação de valores JavaScript do ATOM. Implementa `Value` de 64 bits com NaN-boxing (MEM-01), cobrindo `undefined`, `null`, booleanos, números, BigInt, símbolos, strings e referências para objetos no heap.

## API

Ainda sem API pública; será definida na MEM-01.

## Invariantes

- Todo `Value` mantido durante uma alocação precisa estar em um handle do `atom_gc`.
- Tags do NaN-boxing preservam ponteiros, inteiros e doubles sem ambiguidade.
- Strings JavaScript são UTF-16; este crate não converte para `String` do Rust dentro do motor.
- `unsafe` é permitido aqui, sempre acompanhado de `// SAFETY:`.
- Entrada do usuário nunca pode causar panic.
