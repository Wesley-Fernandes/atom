# atom_objects

## Função

Objetos com shapes/hidden classes (MEM-06), strings Latin-1/UTF-16, ropes e internamento (MEM-05), arrays por tipo de elemento (MEM-07) e as traits que permitem a `atom_interp` e `atom_builtins` conversarem sem se importarem.

## API

Ainda sem API pública; será definida na MEM-05.

## Invariantes

- Strings JavaScript são UTF-16; surrogates isolados são preservados e não há conversão para `String` do Rust dentro do motor.
- A ordem de enumeração das propriedades segue a especificação ECMAScript.
- Toda escrita de referência no heap passa pela função de write barrier do `atom_gc`.
- Qualquer chamada que execute JS pode alterar objetos e desanexar buffers: revalidar depois.
- `unsafe` é permitido aqui, sempre acompanhado de `// SAFETY:`.
- `atom_interp` e `atom_builtins` não podem depender um do outro; falam por traits definidas aqui.
