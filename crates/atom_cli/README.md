# atom_cli

## Função

Binário `atom` do ATOM: execução de arquivos `.ts`/`.js`, `-e`, `-p`, REPL (RT-06), resolução sem extensão (RT-08), `atom watch` (RT-09) e `atom watch --hot` (RT-10).

## Ajuda

Execute `atom help`, `atom -h` ou `atom --help` para listar os comandos e opções
disponíveis.

## Comandos de projeto

- `atom install` instala as dependências listadas em `dependencies` e
  `devDependencies` no `package.json`.
- `atom install -D <pacote>` registra o pacote em `devDependencies`;
  `--save-dev` é equivalente.
- `atom remove <pacote>` remove o pacote das dependências e de `node_modules`.
- `atom init` cria os arquivos iniciais do projeto.
- `atom build` transpila arquivos TypeScript para JavaScript em `dist/`,
  preservando a estrutura de diretórios e gerando source maps. Copia arquivos
  JavaScript; não faz type-check nem bundling.
- `atom app [--terminal] [--entry <arquivo>] [--out <exe>] [dir]` empacota um
  diretório buildado (ex.: `dist/`) em um executável console autocontido. O exe é
  uma cópia do `atom.exe` com os arquivos anexados; ao abrir, ele extrai o pacote
  para `%LOCALAPPDATA%\atom\apps\<hash>` e roda o entrypoint como `node index.js`
  (`process.argv[1]` é o entrypoint e `argv[2..]` são os argumentos do app).
  Sem `--out`, gera `<nome>.exe` no diretório atual. Inclui `node_modules` do
  diretório ou do projeto (pai) quando existir.
- `atom version` exibe a versão instalada.

## API

Ainda sem API pública; será definida na RT-06.

## Invariantes

- Entrada do usuário nunca pode causar panic ou estouro da pilha nativa.
- Usa `atom_runtime` e `atom_vm`; não acessa o interior do motor.
- Resolve caminhos no Windows (letra de unidade e `\`) sem assumir bash ou make.
- Subcomandos têm prioridade sobre arquivos homônimos (`atom watch` versus `atom ./watch`).
- `unsafe` não é permitido neste crate.
