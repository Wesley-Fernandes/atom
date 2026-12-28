# Testes práticos de compatibilidade do ATOM

Registro inicial: 2026-12-27.
Atualizado em: 2026-12-28.

Este documento separa o que já foi exercitado do que ainda precisa de uma
implementação real e de testes. "Compatível" aqui não significa que uma API
com o mesmo nome tenha toda a semântica do Node.js.

## Como reproduzir

Na raiz do repositório:

```powershell
cargo xtask check
cargo xtask lint
cargo xtask test --changed
cargo build -p atom_cli
```

Resultado atual: os três comandos `xtask` e o build passam. O fixture npm também
valida os frameworks e transportes fixados:

```powershell
Set-Location tests\compat
npm run diagnose:frameworks
npm run test:express
npm run test:koa
npm run test:fastify
npm run test:ws
npm run test:socketio
```

Resultado atual: todos os comandos acima passam. `diagnose:frameworks` carrega
Express, Fastify, Koa, `socket.io` e `socket.io-client`; `test:express` e
`test:koa` sobem servidores reais no ATOM e recebem `GET /ping` de um cliente
Node separado.

Os scripts usam `target\debug\atom.exe` por padrão e aceitam `ATOM_BIN` para
apontar outro binário. O teste Socket.IO executa polling e WebSocket por padrão;
para selecionar um só transporte, defina `SOCKETIO_TRANSPORT` como `polling` ou
`websocket`. Em um checkout sem `node_modules`, rode `npm ci` em `tests\compat`.

## Executado

| Área | Cobertura atual | Resultado |
| --- | --- | --- |
| Imports nativos | `node:path`, `node:events` e `atom:fs` em ESM; `require("atom:fs")`; verificação de `fs.readFileSync` | Passou |
| `fs` | Criar diretório/arquivo, ler, listar, erro `ENOENT` e remover | Passou |
| TCP | Servidor e cliente em loopback, troca de dados e encerramento | Passou |
| HTTP | `http.createServer`, requisição HTTP/1.1 por TCP, rota `/ping`, JSON, cabeçalhos `Date`/keep-alive; resposta simples sem `Content-Type` automático | Passou |
| Express | Express 4.21.2 carregado pelo ATOM; `app.listen()` em loopback e rota `GET /ping` com `res.json()` validada por cliente Node separado | Passou (`Set-Location tests\compat; npm run test:express`) |
| Koa | Koa 2.16.0 carregado pelo ATOM; middleware `async` e rota `GET /ping` com corpo JSON validada por cliente Node separado | Passou (`Set-Location tests\compat; npm run test:koa`) |
| Fastify | Fastify 5.2.1 executando no ATOM, servidor real em loopback e cliente Node separado validando `GET /ping` com resposta JSON | Passou (`Set-Location tests\compat; npm run test:fastify`) |
| Parser HTTP | Rejeição de `Transfer-Encoding` junto com `Content-Length` e de `Content-Length` duplicado | Passou |
| UDP | Envio e recebimento entre sockets locais | Passou |
| WebSocket | HTTP Upgrade/frame com peer local e Tungstenite; cliente ATOM e servidor HTTP com o pacote real `ws@8.18.3` em processo separado, echo de texto e binário nas duas direções | Passou (`Set-Location tests\compat; npm run test:ws`) |
| Socket.IO | Servidor ATOM + `socket.io@4.8.1` e cliente npm em processo separado; handshake e echo JSON por long-polling e WebSocket | Passou (`Set-Location tests\compat; npm run test:socketio`) |
| `URLSearchParams` | `entries()`/iterabilidade e conversão via `Object.fromEntries`, exigida pelo Engine.IO | Passou |
| CommonJS `require` | Resolução relativa ao arquivo do módulo, inclusive quando o `require` é chamado depois do carregamento | Passou em regressão do loader |
| RegExp | Classes com escapes `\0`, `\xHH`, `\uHHHH` e escapes Unicode entre chaves no BMP; `exec` aplica conversão de objetos | Passou nos testes unitários; `ajv`, `ajv-formats` e `fast-uri` carregam |
| Destructuring | Chaves computadas avaliadas como expressões e excluídas corretamente de object rest | Passou para declarações e atribuições |
| Corpo HTTP de entrada | Eventos `data`/`end` no `IncomingMessage`, usados pelo POST do Engine.IO | Passou no teste end-to-end de Socket.IO polling |
| Utilitários populares | `Buffer`, streams, `path`, `URL`, `crypto`, `zlib`, `worker_threads`, SQLite e WebAssembly em smoke tests | Passou nos casos listados nos testes |
| Handler estilo Express | Aplicação mínima escrita dentro do teste, ligada a `http.createServer` e chamada com `/ping` | Passou; não usa o pacote Express e foi mantido como regressão de baixo nível |
| Object.prototype (Anexo B) | `__defineGetter__`, `__defineSetter__`, `__lookupGetter__` e `__lookupSetter__`, inclusive busca no protótipo e descritores de acesso | Passou (`crates/atom_node/src/compat_tests.rs`) |
| Funções async/geradoras | Protótipos distintos para `GeneratorFunction`, `AsyncFunction` e `AsyncGeneratorFunction`; `Function.prototype.constructor === Function` | Passou (`crates/atom_interp/src/tests_bc09_10.rs`) |
| `net.Server.listen` | Evento `listening` e callback chamados de forma assíncrona, com `this` igual ao servidor e retorno do próprio servidor | Passou (`crates/atom_node/src/compat_tests.rs`) |
| `Buffer.allocUnsafeSlow` | Expoe função compatível e devolve `Buffer` válido, usado por `safe-buffer` no caminho de `res.json()` do Express | Passou (`crates/atom_node/src/compat_tests.rs`) |

Os testes de compatibilidade ficam nos testes unitários de
`crates/atom_node/src/compat_tests.rs`; os testes do loader e runtime ficam em
`crates/atom_runtime/src/tests.rs`. Os fixtures npm e os clientes externos ficam
em `tests\compat`.

## Limitações encontradas

- **HTTP/2 e TLS/HTTPS ainda não têm implementação.** As APIs de transporte
  agora falham explicitamente em vez de aceitar conexões inseguras ou fazer
  downgrade silencioso.
- A classe global `WebSocket` e o servidor HTTP interoperam com `ws@8.18.3`
  para echo de texto e binário em ambos os sentidos. O cliente `wss://`
  depende do suporte TLS, ainda pendente. A cobertura ainda não cobre todos os
  cenários de fragmentação/limites.
- Socket.IO 4.8.1 completa o handshake e o echo JSON por polling e WebSocket.
- Os testes de Express, Koa e Fastify cobrem somente uma rota `GET /ping` sem
  banco, arquivos estáticos, sessões ou plugins. O Fastify usa um serializer
  JSON sem schema no teste atual; validação de schemas e compatibilidade de
  plugins ainda precisam de testes. Timeouts HTTP do servidor diferentes de
  zero também não são suportados.
- O smoke test de carregamento dos pacotes fixados em `tests/compat`:

  | Pacote fixado | Resultado no ATOM |
  | --- | --- |
  | Express 4.21.2 | Carrega; servidor real e `GET /ping` com resposta JSON passaram |
  | Fastify 5.2.1 | Carrega; servidor real e `GET /ping` com resposta JSON passaram |
  | Koa 2.16.0 | Carrega; middleware `async` e `GET /ping` com resposta JSON passaram |
  | Socket.IO 4.8.1 | Carrega; echo por polling e WebSocket passou |
  | socket.io-client 4.8.1 | Carrega; echo por polling e WebSocket passou |

  Socket.IO e `socket.io-client` passaram o teste de interoperabilidade nos
  dois transportes. Os escapes de classe RegExp corrigiram o carregamento de
  dependências usadas por Fastify; `is-regex` e `safe-regex-test` também passam
  o smoke test. O fixture fixa as versões em `tests/compat/package-lock.json`;
  `ws@8.18.3` também passou teste de interoperabilidade.
- O parser atual ainda não suporta escapes Unicode `\u{...}` acima de U+FFFF
  em RegExp.
- `npm install` informou 7 vulnerabilidades nas dependências fixadas do
  fixture (1 moderada e 6 altas). As versões não foram atualizadas
  automaticamente para evitar alterar o conjunto de compatibilidade testado.
- O servidor HTTP atual é exercitado por helpers de loopback do runtime
  (`acceptOne`/`readOnce`) e pelos clientes Node reais dos fixtures de
  framework e transporte. Isso valida o caminho local coberto pelo ATOM, mas
  não substitui testes de carga, entrada malformada ou tráfego de produção.

## Próximos testes recomendados

1. Implementar TLS/HTTPS e HTTP/2 reais, incluindo testes de interoperabilidade;
   até lá, as APIs não suportadas retornam erro explícito.
2. Separar o servidor HTTP em teste próprio e cobrir múltiplas requisições
   keep-alive, encerramento, erros do handler, timeouts e concorrência.
3. Ampliar a cobertura dos frameworks para middlewares, tratamento de erros,
   arquivos estáticos e corpos de requisição no Express/Koa; schemas e plugins
   no Fastify.
4. Ampliar os casos de compatibilidade de `Buffer`, streams e APIs Node usadas
   por frameworks, mantendo as versões fixadas no fixture.
