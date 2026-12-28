# atom_node

## Função

Camada de compatibilidade com Node.js 26: `console`, `util`, `process`, `events`, `Buffer`, streams, `fs`, rede (`net`, `dns`, `tls`, `http`, `https`, `http2`, `WebSocket`), `crypto`, `zlib`, `worker_threads`, `node:test`, `node:sqlite` e `WebAssembly` (ND-01 a ND-19).

## API

`atom_node::install_node_compat(ctx: &mut atom_vm::VmContext) -> Result<(), atom_vm::VmError>` instala `require("node:*")` e os módulos/APIs compatíveis com Node.js 26 (`console`, `util`, `process`, `events`, `AbortController`, `Buffer`, `stream`, `stream/web`, `path`, `url`, `querystring`, `string_decoder`, `assert`, `fs`, `fs/promises`, `async_hooks`, `TextEncoder`/`TextDecoder`/`Blob`/`structuredClone`, `net`, `dns`, `tls`, `http`, `https`, `fetch`, `http2`, `WebSocket`, `dgram`, `child_process`, `os`, `tty`, `readline`, `worker_threads`, `cluster`, `crypto`, `zlib`, `vm`, `node:test`, `node:sqlite`, `WebAssembly`).

Importações de builtins também aceitam o alias `atom:<builtin>`, por exemplo
`import fs from "atom:fs"`, além de `node:<builtin>` e nomes sem prefixo.

Consulte [os testes práticos de compatibilidade](../../docs/testes-praticos-compatibilidade.md)
para cobertura executada e limitações conhecidas de HTTP, WebSocket e pacotes npm.

WebSocket `ws://` tem teste de interoperabilidade de texto e binário com
`ws@8.18.3`; `wss://` depende de TLS e ainda não está disponível. APIs TLS/
HTTPS e HTTP/2 ainda não implementadas retornam erros explícitos, sem fallback
para TCP ou HTTP/1.1.

## Invariantes

- Comportamento e códigos de erro compatíveis com Node.js 26 no Windows.
- Acessa o motor somente por `atom_vm` e o runtime por `atom_runtime`; não importa o interior do motor.
- Qualquer chamada que execute JS pode alterar objetos e desanexar buffers: revalidar depois.
- Entrada do usuário nunca pode causar panic.
- `unsafe` não é permitido neste crate.
