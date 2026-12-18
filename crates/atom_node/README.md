# atom_node

## Função

Camada de compatibilidade com Node.js 26: `console`, `util`, `process`, `events`, `Buffer`, streams, `fs`, rede (`net`, `dns`, `tls`, `http`, `https`, `http2`, `WebSocket`), `crypto`, `zlib`, `worker_threads`, `node:test`, `node:sqlite` e `WebAssembly` (ND-01 a ND-19).

## API

Ainda sem API pública; será definida na ND-01.

## Invariantes

- Comportamento e códigos de erro compatíveis com Node.js 26 no Windows.
- Acessa o motor somente por `atom_vm` e o runtime por `atom_runtime`; não importa o interior do motor.
- Qualquer chamada que execute JS pode alterar objetos e desanexar buffers: revalidar depois.
- Entrada do usuário nunca pode causar panic.
- `unsafe` não é permitido neste crate.
