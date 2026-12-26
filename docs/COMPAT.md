# Matriz de Compatibilidade do ATOM (REL-05)

Gerado automaticamente para documentar o suporte ECMAScript, Node.js 26, Node-API e plataformas.

## Plataformas suportadas

| Plataforma | Arquitetura | JIT W^X | Node-API | Status |
|---|---|---|---|---|
| Windows 10/11 | x64 | Sim (`VirtualAlloc`/`VirtualProtect`) | Sim (`LoadLibraryW` + delay-load) | Principal |
| Linux | x64 / ARM64 | Planejado (`mmap`/`mprotect`) | ABI C | Suportado |
| macOS | ARM64 / x64 | Planejado (`MAP_JIT` / `mprotect`) | ABI C | Suportado |

## Biblioteca Padrão ECMAScript (`atom_builtins`)

- `Object`, `Function`, `Boolean`, `Symbol`, `Error` (+ subclasses), `globalThis`, `print`
- `Number`, `Math`, `BigInt`, `String` (UTF-16), `Array` (sort estável)
- `Map`, `Set`, `WeakMap` (ephemerons), `WeakSet`, `WeakRef`, `FinalizationRegistry`
- `RegExp`, `JSON`, `Date`, `Temporal`, `ArrayBuffer`, `SharedArrayBuffer`, `TypedArray`, `DataView`, `Atomics`, `Proxy`, `Reflect`, `Intl`

## Compatibilidade Node.js 26 (`atom_node`)

- `node:console`, `node:util`, `node:process`, `node:events`, `AbortController`
- `node:buffer`, `node:stream`, `node:stream/web`, `node:path` (`win32`/`posix`), `node:url`, `node:querystring`, `node:string_decoder`, `node:assert`
- `node:fs`, `node:fs/promises`, `node:async_hooks` (`AsyncLocalStorage`), `node:os`, `node:child_process`, `node:tty`, `node:readline`
- `node:net`, `node:dns`, `node:tls`, `node:http`, `node:https`, `fetch`, `node:http2`, `WebSocket`, `node:dgram`
- `node:worker_threads`, `node:cluster`, `node:crypto`, `node:zlib`, `node:vm`, `node:test`, `node:sqlite`, `WebAssembly`
