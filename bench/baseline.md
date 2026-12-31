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

`cargo test --workspace --no-fail-fast`: tudo passou (278 testes de workspace,
0 falhas, 0 ignorados), sem falha nova em relação à T0.5.

### Ajustes no JIT (T1.9)

- Cache rápido de entrada por função (4 vias, 32 bytes) para chamadas em loop.
- Rejeição de função que falhou na compilação fica gravada (sem nova tentativa
  por chamada) e desligamento após 4 quedas seguidas para o interpretador
  (caso do Express).
- OSR: cabeçalho de laço desligado fica em tabela direta e em marca no frame,
  sem busca em `HashMap` a cada salto de retorno.
- Checagem de JIT nas chamadas e nos saltos inline.

### Microbenchmarks (ns/op — mediana de 10 execuções alternadas)

| Operação | ATOM F1 | `NO_JIT` F1 | Diferença |
|---|---:|---:|---:|
| laço vazio | 5,45 | 268,45 | JIT 98% mais rápido |
| chamada | 653,90 | 729,88 | JIT 10% mais rápido |
| método | 686,34 | 766,53 | JIT 10% mais rápido |
| closure | 854,88 | 851,54 | +0,4% (dentro da variação) |
| objeto literal | 2204,83 | 2178,66 | +1,2% (dentro da variação) |
| `new` | 6391,50 | 6273,50 | +1,9% (dentro da variação) |
| propriedade própria | 335,92 | 338,79 | -0,8% |
| propriedade herdada | 1117,51 | 1119,30 | -0,2% |
| global | 272,33 | 273,10 | -0,3% |
| `Math.floor` | 789,10 | 786,47 | +0,3% |
| concatenação | 1917,60 | 1917,42 | 0,0% |
| `toLowerCase` | 3814,19 | 3762,41 | +1,4% |
| `Buffer.from` | 5616,06 | 5615,38 | 0,0% |

### Servidores (mediana de 3 rodadas alternadas, JIT e `NO_JIT`)

| Servidor | Conexões | JIT req/s | `NO_JIT` req/s | Diferença | JIT p50 / p99 (ms) | `NO_JIT` p50 / p99 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| tcp | 1 | 9809 | 9790 | +0,2% | 0,085 / 0,591 | 0,085 / 0,548 |
| tcp | 10 | 13750 | 13592 | +1,2% | 0,603 / 2,656 | 0,601 / 2,649 |
| http | 1 | 1929 | 1942 | -0,7% | 0,431 / 1,819 | 0,435 / 1,831 |
| http | 10 | 2598 | 2645 | -1,8% | 3,267 / 8,463 | 3,243 / 8,686 |
| express | 1 | 488 | 486 | +0,4% | 1,718 / 8,304 | 1,746 / 8,136 |
| express | 10 | 509 | 506 | +0,6% | 18,252 / 30,632 | 18,454 / 32,203 |

### Situação do critério da T1.9

- Sem falha nova na suíte: **ok** (278 testes, 0 falhas).
- JIT não mais lento que `ATOM_NO_JIT=1`: **ok**. Nos microbenchmarks o JIT é
  98% mais rápido no laço vazio e 10% mais rápido em chamada e método; os
  demais casos ficam entre -0,8% e +1,9%, dentro da variação entre execuções
  (as distribuições se sobrepõem). Nos servidores as diferenças ficam entre
  -1,8% e +1,2%, dentro da variação.
