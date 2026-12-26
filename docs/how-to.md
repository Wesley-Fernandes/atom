# Como usar o ATOM

Guia prático para compilar, executar scripts JavaScript/TypeScript, usar a CLI, o modo `watch`, APIs compatíveis com Node.js e testar o motor.

---

## 1. Compilação e execução básica

Compilar a CLI (`atom.exe` no Windows):

```powershell
cargo build -p atom_cli
```

Executar diretamente via Cargo ou pelo binário em `target/debug/atom.exe`:

```powershell
# Executar um arquivo JavaScript ou TypeScript
cargo run -p atom_cli -- caminho/para/arquivo.ts

# Medir o tempo total de execução de um arquivo
atom --bench caminho/para/arquivo.ts

# Executar sem extensão (resolução automática: .ts, .tsx, .mts, .cts, .js, .jsx, .mjs, .cjs ou index/)
cargo run -p atom_cli -- ./meu_projeto/index
```

> Arquivos `.d.ts`, `.d.mts` e `.d.cts` nunca são executados.

---

## 2. Comandos da CLI (`atom`)

### Avaliar código inline (`-e` / `--eval` e `-p` / `--print`)

```powershell
# Executar script sem imprimir retorno
atom -e "console.log(1 + 2)"

# Avaliar expressão e imprimir o resultado formatado
atom -p "Math.imul(6, 7)"
```

### REPL interativo

Sem argumentos, o `atom` abre o REPL interativo:

```powershell
atom
> 10 + 32
42
> .help
> .exit
```

### Modo Watch e Hot Reload (`watch`)

```powershell
# Reinicia automaticamente o processo filho quando um arquivo observado muda
atom watch ./src/index.ts

# Recarrega módulos preservando globalThis e cancelando timers antigos (--hot)
atom watch --hot ./src/index.ts

# Carregar variáveis de ambiente de arquivo .env
atom --env-file .env ./src/index.ts
```

> O subcomando `watch` tem prioridade: `atom watch` ativa o modo watch; para executar um arquivo chamado `watch`, use `atom ./watch`.

---

## 3. Módulos ESM, CommonJS e TypeScript

- **TypeScript / TSX**: transpilado automaticamente na carga sem etapa de build separada (`oxc_transformer`).
- **ESM (`import` / `export`)**: `.mts`, `.mjs`, ou arquivos `.ts`/`.js` com sintaxe `import`/`export`.
- **CommonJS (`module.exports`, `__filename`, `__dirname`)**: `.cts`, `.cjs` e scripts clássicos, com suporte a caminhos Windows (`C:\...`).

---

## 4. Biblioteca Padrão e Compatibilidade Node.js 26

O ATOM inclui a biblioteca padrão ECMAScript (`atom_builtins`) e a camada Node.js (`atom_node`):

- **ECMAScript**: `Object`, `Function`, `Error`, `Symbol`, `Number`, `Math`, `BigInt`, `String` (UTF-16), `Array` (`sort` estável), `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`, `RegExp`, `JSON`, `Date`, `Temporal`, `ArrayBuffer`, `SharedArrayBuffer`, TypedArrays, `DataView`, `Atomics`, `Proxy`, `Reflect`, `Intl`.
- **Timers e Event Loop**: `process.nextTick`, `queueMicrotask`, `setTimeout`, `setInterval`, `setImmediate`.
- **Módulos `node:*`**: `node:console`, `node:util`, `node:process`, `node:events` (`EventEmitter`, `AbortController`), `node:buffer` (`Buffer`), `node:stream`, `node:stream/web`, `node:path` (`win32`/`posix`), `node:url`, `node:querystring`, `node:string_decoder`, `node:assert`, `node:fs`, `node:fs/promises`, `node:async_hooks` (`AsyncLocalStorage`), `node:net`, `node:dns`, `node:tls`, `node:http`, `node:https`, `fetch`, `node:http2`, `WebSocket`, `node:dgram`, `node:child_process`, `node:os`, `node:tty`, `node:readline`, `node:worker_threads`, `node:cluster`, `node:crypto`, `node:zlib`, `node:vm`, `node:test`, `node:sqlite`, `WebAssembly`.

---

## 5. Usando o motor em Rust (`atom_vm`)

```rust
use atom_vm::{Value, VmContext};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ctx = VmContext::new()?;

    ctx.register_global_fn("dobro", 1, |host, _this, args| {
        let n = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
        Ok(Value::from_f64(n * 2.0))
    })?;

    let resultado = ctx.eval_expression("dobro(21)")?;
    println!("{}", ctx.format_value(resultado)?); // 42
    Ok(())
}
```

Para startup mínimo com carregamento tardio da stdlib:

```rust
let mut ctx = VmContext::new_minimal();
let v = ctx.eval_expression("10 + 32")?;
ctx.ensure_stdlib()?; // instala builtins sob demanda
```

---

## 6. Testes, lint e ferramentas do workspace (`cargo xtask`)

```powershell
# Verificação de compilação de todo o workspace
cargo xtask check

# Formatação (rustfmt) e lint estrito (clippy -D warnings)
cargo xtask lint

# Rodar testes de um crate específico
cargo xtask test atom_builtins
cargo xtask test atom_node

# Rodar testes apenas dos crates afetados pelas mudanças no git
cargo xtask test --changed

# Rodar com GC stress (coleta antes de cada alocação)
$env:ATOM_GC_STRESS="1"
cargo test -p atom_gc -p atom_objects -p atom_builtins -p atom_napi
Remove-Item Env:ATOM_GC_STRESS
```
