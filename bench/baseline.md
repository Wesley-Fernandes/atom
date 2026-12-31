# Baseline da Fase 0 (v2)

Data: 2026-12-30
Commit medido: `4122e0b` (`v2(T0.3): adiciona benchmarks de servidor`)
Build: `cargo build -p atom_cli --release` (perfil release)

## Ambiente

- Máquina: Intel(R) Core(TM) i5-4570 CPU @ 3.20GHz (4 núcleos / 4 threads, 3201 MHz), 16 GB RAM
- Sistema: Microsoft Windows 10 Pro 10.0.19045 (build 19045, 64 bits)
- Rust: `rustc 1.100.1 (20ddd0171 2026-11-25)` (`x86_64-pc-windows-msvc`)
- ATOM: `atom 0.1.16` (`target/release/atom.exe`)
- Node.js: `v26.15.0`
- Express: `4.21.2` (instalado em `tests/compat/node_modules` via `npm ci`)

## Método

- Mediana de 3 execuções para cada caso.
- Microbenchmarks (`bench/micro.js`): cada execução completa do arquivo em Node,
  ATOM e ATOM com `ATOM_NO_JIT=1`.
- Servidores (`bench/tcp.js`, `bench/http.js`, `bench/express.js`): gerador
  `bench/load.js` com 1 e 10 conexões, 2000 ms por amostra, 3 amostras por
  caso (`--runs 3`, mediana calculada pelo gerador). O valor de
  `respostas/conexão` é a mediana de cada conexão entre as 3 amostras.

Comandos usados:

```powershell
node bench/micro.js
target/release/atom.exe bench/micro.js
$env:ATOM_NO_JIT = "1"; target/release/atom.exe bench/micro.js; Remove-Item Env:ATOM_NO_JIT

node bench/load.js all --engine node --connections 1,10 --duration 2000 --runs 3 --json
node bench/load.js all --engine atom --connections 1,10 --duration 2000 --runs 3 --json
$env:ATOM_NO_JIT = "1"; node bench/load.js all --engine atom --connections 1,10 --duration 2000 --runs 3 --json; Remove-Item Env:ATOM_NO_JIT
```

## Microbenchmarks (ns/op)

Valores menores são melhores.

| Operação | Node | ATOM | ATOM `ATOM_NO_JIT=1` |
|---|---:|---:|---:|
| laço vazio (`empty-loop`) | 0,44 | 5,18 | 478,11 |
| chamada (`call`) | 0,45 | 1108,96 | 1013,26 |
| método (`method`) | 0,44 | 1212,00 | 1105,78 |
| closure (`closure`) | 1,30 | 1264,48 | 1139,96 |
| objeto literal (`object-literal`) | 0,67 | 2316,77 | 2334,54 |
| `new` | 0,67 | 6176,57 | 6040,64 |
| propriedade própria (`own-property`) | 0,45 | 577,32 | 575,86 |
| propriedade herdada (`inherited-property`) | 0,46 | 1299,97 | 1302,03 |
| global (`global`) | 0,44 | 2501,00 | 2489,94 |
| `Math.floor` (`math-floor`) | 2,17 | 5448,75 | 5489,81 |
| concatenação (`concat`) | 23,27 | 1995,00 | 1970,92 |
| `toLowerCase` (`tolowercase`) | 21,17 | 4070,44 | 4167,12 |
| `Buffer.from` (`buffer-from`) | 82,51 | 13994,83 | 13199,67 |

## Servidores — Node.js

| Servidor | Conexões | req/s | p50 (ms) | p95 (ms) | p99 (ms) | Respostas por conexão |
|---|---:|---:|---:|---:|---:|---|
| tcp | 1 | 22284 | 0,040 | 0,070 | 0,097 | 44559 |
| tcp | 10 | 68788 | 0,142 | 0,186 | 0,257 | 13764,13762,13750,13762,13766,13741,13741,13755,13737,13762 |
| http | 1 | 8535 | 0,105 | 0,164 | 0,207 | 17069 |
| http | 10 | 16104 | 0,590 | 0,783 | 1,006 | 3221,3220,3225,3220,3224,3216,3221,3219,3222,3220 |
| express | 1 | 6922 | 0,133 | 0,195 | 0,249 | 13839 |
| express | 10 | 15941 | 0,597 | 0,791 | 0,991 | 3188,3187,3186,3188,3185,3186,3186,3192,3185,3191 |

## Servidores — ATOM

| Servidor | Conexões | req/s | p50 (ms) | p95 (ms) | p99 (ms) | Respostas por conexão |
|---|---:|---:|---:|---:|---:|---|
| tcp | 1 | 7677 | 0,118 | 0,173 | 0,215 | 15355 |
| tcp | 10 | 10759 | 0,886 | 1,122 | 1,322 | 2158,2147,2154,2151,2153,2152,2143,2141,2147,2156 |
| http | 1 | 1730 | 0,554 | 0,696 | 0,800 | 3460 |
| http | 10 | 2250 | 4,308 | 5,230 | 7,766 | 451,452,452,451,451,451,450,451,451,450 |
| express | 1 | 368 | 2,584 | 2,979 | 8,158 | 737 |
| express | 10 | 380 | 25,091 | 33,531 | 35,013 | 77,78,77,77,77,77,77,77,77,77 |

## Servidores — ATOM com `ATOM_NO_JIT=1`

| Servidor | Conexões | req/s | p50 (ms) | p95 (ms) | p99 (ms) | Respostas por conexão |
|---|---:|---:|---:|---:|---:|---|
| tcp | 1 | 8282 | 0,108 | 0,159 | 0,197 | 16561 |
| tcp | 10 | 11629 | 0,821 | 1,043 | 1,269 | 2326,2323,2323,2324,2325,2325,2335,2320,2325,2328 |
| http | 1 | 1837 | 0,522 | 0,662 | 0,801 | 3675 |
| http | 10 | 2384 | 4,072 | 4,736 | 7,805 | 478,480,478,478,478,477,478,477,477,477 |
| express | 1 | 446 | 2,098 | 2,492 | 8,129 | 893 |
| express | 10 | 474 | 19,947 | 28,939 | 29,898 | 97,97,96,96,96,96,96,96,95,95 |

## Observações

- No Windows, o JIT atual só mostra ganho expressivo em `empty-loop`; nos
  demais microbenchmarks e nos servidores o resultado fica próximo de
  `ATOM_NO_JIT=1` (e um pouco pior em alguns casos de servidor), o que é
  coerente com as tarefas da Fase 1 (recompilação/cache do JIT, erros no
  caminho quente, cache de globais e índice de shapes).
- O baseline de CPU anterior (`bench/baseline.json`, fases antigas) não foi
  alterado; este arquivo registra os benchmarks novos da v2.

## Fechamento da Fase 1 (T1.9)

Data: 2026-12-31
Commit medido: `bfd3aeb` (`v2(T1.8): testa cache de nomes do JIT e compila funções com retorno morto`)
Build: `cargo build -p atom_cli --release`
Método: igual à T0.4 (mediana de 3 execuções; `bench/micro.js` e
`node bench/load.js all --engine atom --connections 1,10 --duration 2000 --runs 3 --json`).

### Suíte completa

`cargo test --workspace --no-fail-fast`: tudo passou (265 testes de workspace,
0 falhas, 0 ignorados), sem falha nova em relação à T0.5.

### Microbenchmarks (ns/op — mediana)

| Operação | Node | ATOM T0.4 | ATOM F1 | `NO_JIT` T0.4 | `NO_JIT` F1 |
|---|---:|---:|---:|---:|---:|
| laço vazio | 0,45 | 5,18 | 5,25 | 478,11 | 287,28 |
| chamada | 0,49 | 1108,96 | 729,88 | 1013,26 | 717,06 |
| método | 0,48 | 1212,00 | 782,03 | 1105,78 | 739,17 |
| closure | 1,36 | 1264,48 | 1020,02 | 1139,96 | 868,79 |
| objeto literal | 0,74 | 2316,77 | 2126,71 | 2334,54 | 2156,71 |
| `new` | 0,71 | 6176,57 | 6341,12 | 6040,64 | 6166,71 |
| propriedade própria | 0,48 | 577,32 | 366,21 | 575,86 | 367,54 |
| propriedade herdada | 0,48 | 1299,97 | 1162,89 | 1302,03 | 1138,20 |
| global | 0,48 | 2501,00 | 292,08 | 2489,94 | 286,67 |
| `Math.floor` | 2,29 | 5448,75 | 790,13 | 5489,81 | 791,56 |
| concatenação | 26,25 | 1995,00 | 1831,71 | 1970,92 | 1833,08 |
| `toLowerCase` | 22,75 | 4070,44 | 3869,97 | 4167,12 | 3995,38 |
| `Buffer.from` | 88,73 | 13994,83 | 6427,17 | 13199,67 | 5396,81 |

### Servidores — ATOM F1

| Servidor | Conexões | req/s | p50 (ms) | p95 (ms) | p99 (ms) |
|---|---:|---:|---:|---:|---:|
| tcp | 1 | 9224 | 0,085 | 0,155 | 0,377 |
| tcp | 10 | 12124 | 0,673 | 1,447 | 2,819 |
| http | 1 | 1848 | 0,458 | 0,962 | 1,796 |
| http | 10 | 2414 | 3,509 | 6,065 | 8,642 |
| express | 1 | 438 | 1,931 | 3,403 | 8,086 |
| express | 10 | 462 | 19,990 | 31,096 | 38,541 |

### Servidores — ATOM F1 com `ATOM_NO_JIT=1`

| Servidor | Conexões | req/s | p50 (ms) | p95 (ms) | p99 (ms) |
|---|---:|---:|---:|---:|---:|
| tcp | 1 | 9738 | 0,085 | 0,147 | 0,314 |
| tcp | 10 | 13753 | 0,592 | 1,086 | 2,635 |
| http | 1 | 1990 | 0,425 | 0,873 | 1,796 |
| http | 10 | 2648 | 3,227 | 5,805 | 8,503 |
| express | 1 | 485 | 1,732 | 3,196 | 8,186 |
| express | 10 | 502 | 18,180 | 29,231 | 32,283 |

### Situação do critério da T1.9

- Sem falha nova na suíte: **ok**.
- JIT não mais lento que `ATOM_NO_JIT=1`: **não atendido**. O JIT é ~2x mais
  rápido no laço vazio e empata em `global`/`Math.floor`, mas fica de 2% a
  17% mais lento em chamada, método, closure, `new` e `Buffer.from`, e de 4%
  a 8% atrás do `NO_JIT` nos seis casos de servidor. O JIT antigo chama o
  interpretador via host nas operações com `Call`/`GetProp`, o que custa mais
  que o IC do interpretador. Isso precisa de ajuste no JIT (ou de restringir
  quando ele é usado), fora do escopo desta tarefa.
- `cargo xtask bench all` foi iniciado mas não terminou no tempo disponível
  (`richards` no ATOM levou ~44 s por execução); nenhum resultado dele foi
  aproveitado aqui.
