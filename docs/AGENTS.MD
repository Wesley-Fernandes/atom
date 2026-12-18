# ATOM

Motor JavaScript/TypeScript próprio em Rust, com runtime compatível com Node.js 26. Não usar V8 nem JavaScriptCore.

Ambiente principal: Windows 10 x64, toolchain `msvc`. Não assumir bash, make ou caminhos com `/`.

## Comandos (criados nas tarefas F-04 e F-10)

- `cargo xtask check`
- `cargo xtask test <crate> [nome]`
- `cargo xtask test --changed`
- `cargo xtask lint`
- `cargo xtask t262 <filtro>`
- `cargo xtask bench <nome>`
- `cargo xtask project sync [--dry-run]`

## O que ler

1. Este arquivo.
2. A tarefa em `docs/tasks/` (antes da F-08, em `ATOM_ROADMAP.md`).
3. O `README.md` do crate.
4. Apenas os arquivos necessários para a tarefa.

Não abrir `target/`, `tests/test262/` ou `tests/node/` sem necessidade. Para um teste que falhou, abrir só aquele arquivo.

## Como trabalhar

- Uma tarefa por sessão. Se não couber, dividir a tarefa antes de programar.
- Ao concluir uma tarefa: marcar `[x]` em `docs/tasks/`, subir a versão do workspace, atualizar `docs/STATUS.md` e o roadmap e rodar `cargo xtask project sync` para marcar o card como Done no GitHub Project ATOM.
- Teste primeiro.
- Proibido `todo!()` ou stub para fazer compilar.
- Proibido apagar, pular ou alterar teste para passar.
- Na dúvida sobre comportamento, vale a especificação ECMAScript; conferir com o `node`.
- Agentes em paralelo usam worktrees separadas. Proibido `git stash`, `git reset --hard` e `git add .`.
- Arquivo com mais de 500 linhas deve ser dividido.
- Cada crate tem `README.md` de até 80 linhas: função, API e invariantes.
- Não criar dependência circular nem adicionar crate externa sem ADR.

## Regras do motor

- Todo `Value` mantido durante uma alocação precisa estar em um handle.
- Toda escrita de referência no heap passa pela função de write barrier.
- Strings JS são UTF-16. Não converter para `String` do Rust dentro do motor.
- Qualquer chamada que execute JS pode alterar objetos e desanexar buffers: revalidar depois.
- Entrada do usuário nunca pode causar panic ou estouro da pilha nativa.
- `unsafe` só em `value`, `gc`, `objects`, `jit` e `napi`, sempre com `// SAFETY:`.
- Sem efeitos colaterais dentro de `debug_assert!`.

## Testar só o necessário

- Programando: rodar o teste específico ou o crate.
- Antes de entregar: `cargo xtask test --changed`.
- Não rodar `--all` nem o test262 inteiro localmente; isso é do CI.
- Toda mudança de comportamento ganha um teste unitário ou fixture, registrado em `tests/map.toml`.

## Pronto significa

- `check`, `lint` e `test --changed` passam.
- A lista de testes aprovados do test262 não diminuiu.
- Mudanças em `gc` ou `objects` passam com `ATOM_GC_STRESS=1`.
- `docs/STATUS.md` atualizado.
- Card da tarefa marcado como Done no GitHub Project ATOM (`cargo xtask project sync`).