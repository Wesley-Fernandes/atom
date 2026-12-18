# atom_builtins

## Função

Biblioteca padrão ECMAScript do ATOM: `Object`, `Function`, `Error`, `Symbol`, `globalThis`, `Number`, `Math`, `BigInt`, `String`, `Array`, `Map`, `Set`, `RegExp`, `JSON`, `Date`, `Temporal`, `ArrayBuffer`, TypedArrays, `Proxy`, `Reflect` e `Intl`.

## API

Ainda sem API pública; será definida na STD-01.

## Invariantes

- Não importa `atom_interp`: fala com o interpretador por traits definidas em `atom_objects`.
- Strings são UTF-16 e seguem a especificação ECMAScript.
- Qualquer chamada que execute JS pode alterar objetos e desanexar buffers: revalidar depois.
- Sem efeitos colaterais dentro de `debug_assert!`.
- `unsafe` não é permitido neste crate.
