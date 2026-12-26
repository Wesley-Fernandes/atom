# Sobre o ATOM (`about.md`)

**ATOM** é um motor JavaScript e TypeScript próprio escrito em Rust (sem V8 e sem JavaScriptCore), com runtime compatível com Node.js 26, execução direta de `.ts`/`.tsx`/`.js`, biblioteca padrão ECMAScript completa, Node-API e compilação JIT W^X.

---

## 1. Instalação no Windows

### Instalador standalone (recomendado para usuários)
1. Baixe e execute **`atom-setup-x64.exe`** (gerado em `dist/atom-setup-x64.exe`).
2. O instalador extrai o `atom.exe` para `%LOCALAPPDATA%\Programs\atom\bin\atom.exe`, remove instalações antigas e adiciona o `atom` ao `PATH` do usuário.
3. Abra um novo terminal e verifique:

```powershell
atom -p "10 + 32"
```

Opções de linha de comando do instalador:
- `atom-setup-x64.exe /S` — instalação silenciosa
- `atom-setup-x64.exe /uninstall` — remove o `atom.exe` e a entrada do `PATH`

---

## 2. Como iniciar um projeto com ATOM

Crie uma pasta e rode `atom init` para gerar `package.json`, `index.ts` e `.gitignore` automaticamente:

```powershell
mkdir meu-app
cd meu-app
atom init
```

Se quiser instalar pacotes do registro npm:

```powershell
atom i express
```

Ou crie manualmente um `index.ts` (sem precisar de `tsconfig.json` ou etapa de build):

```powershell
mkdir meu-app
cd meu-app
```

Exemplo de `index.ts`:

```ts
const nome: string = "ATOM";
const inicio = Date.now();

console.log(`Olá, ${nome}!`);
console.log(`Finalizado em ${Date.now() - inicio} ms`);
```

Execute direto pelo nome do arquivo ou sem extensão:

```powershell
atom index.ts
# ou apenas:
atom index
```

> Ordem de resolução sem extensão: `.ts`, `.tsx`, `.mts`, `.cts`, `.js`, `.jsx`, `.mjs`, `.cjs` e depois `index/` dentro de diretórios. Arquivos `.d.ts` nunca são executados.

---

## 3. Referência rápida de comandos da CLI (`atom`)

| Comando | O que faz | Exemplo |
|---|---|---|
| `atom <arquivo>` | Executa arquivo `.ts`, `.tsx`, `.js`, `.mjs`, `.cjs` ou sem extensão | `atom src/index.ts` |
| `atom init` | Inicializa projeto com `package.json`, `index.ts` e `.gitignore` | `atom init` |
| `atom i <pkg>` | Instala pacote(s) do npm em `node_modules` e salva no `package.json` (`install`, `add`) | `atom i express` |
| `atom rm <pkg>` | Remove pacote de `node_modules` e do `package.json` (`remove`, `uninstall`) | `atom rm express` |
| `atom run <script>` | Executa um script de `"scripts"` do `package.json` (atalhos: `atom start`, `atom dev`, `atom test`) | `atom run dev` / `atom start` |
| `atom` | Abre o REPL interativo (`.help`, `.exit`) | `atom` |
| `atom -e "<código>"` | Executa código JS inline (`--eval`) | `atom -e "console.log(1 + 2)"` |
| `atom -p "<expr>"` | Avalia expressão e imprime o resultado (`--print`) | `atom -p "Math.imul(6, 7)"` |
| `atom --bench <arquivo>` | Executa e mostra o tempo total no final | `atom --bench teste.ts` |
| `atom watch <entrada>` | Reinicia automaticamente quando arquivos do projeto mudam | `atom watch index.ts` |
| `atom watch --hot <entrada>` | Recarrega módulos preservando `globalThis` e sem duplicar timers | `atom watch --hot index.ts` |
| `atom --env-file <arq> <entrada>` | Carrega variáveis de ambiente antes de executar | `atom --env-file .env index.ts` |

> O subcomando `watch` tem prioridade: `atom watch index` ativa o modo watch; se houver um arquivo chamado `watch`, execute com `atom ./watch`.

---

## 4. APIs e módulos incluídos

- **TypeScript / TSX**: transpilação automática na carga.
- **ECMAScript**: `Object`, `Function`, `Error`, `Symbol`, `Number`, `Math`, `BigInt`, `String` (UTF-16), `Array` (`sort` estável), `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`, `RegExp`, `JSON`, `Date`, `Temporal`, `ArrayBuffer`, `SharedArrayBuffer`, TypedArrays, `DataView`, `Atomics`, `Proxy`, `Reflect`, `Intl`.
- **Event Loop & Timers**: `process.nextTick`, `queueMicrotask`, `setTimeout`, `setInterval`, `setImmediate`.
- **Compatibilidade Node.js (`require("node:...")`)**: `console`, `util`, `process`, `events`, `AbortController`, `Buffer`, `stream`, `stream/web`, `path` (`win32`/`posix`), `url`, `querystring`, `string_decoder`, `assert`, `fs`, `fs/promises`, `async_hooks` (`AsyncLocalStorage`), `net`, `dns`, `tls`, `http`, `https`, `fetch`, `http2`, `WebSocket`, `dgram`, `child_process`, `os`, `tty`, `readline`, `worker_threads`, `cluster`, `crypto`, `zlib`, `vm`, `node:test`, `node:sqlite`, `WebAssembly`.

---

## 5. Comandos para quem desenvolve o motor (repositório)

```powershell
# Compilar e checar todo o workspace
cargo xtask check

# Formatação e Clippy estrito
cargo xtask lint

# Testar apenas os crates alterados
cargo xtask test --changed

# Gerar o instalador Windows standalone (dist/atom-setup-x64.exe)
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```
