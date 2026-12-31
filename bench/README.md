# bench/ — benchmarks do ATOM

## Função

Scripts JavaScript autocontidos usados para acompanhar o desempenho do ATOM contra
os motores de referência (`node`, `node --jitless` e `bun`; o binário `atom` é
incluído automaticamente quando existir em `target/release/` ou em `ATOM_BIN`).

## Arquivos

- `micro.js` — microbenchmarks de operações básicas em ns/op (mesmo arquivo em Node e ATOM).
- `tcp.js`, `http.js`, `express.js` — servidores de benchmark (rodam em Node e ATOM; Express usa `tests/compat/node_modules`, instalável com `npm ci` em `tests/compat`).
- `load.js` — gerador de carga para os servidores; mede req/s, p50, p95, p99 e respostas por conexão com 1 e 10 conexões e acusa resposta inválida. Ex.: `node bench/load.js all --duration 500 --runs 1`.
- `startup.js` — mede o custo de inicialização do processo (tempo externo de parede).
- `richards.js` — escalonador de tarefas (adaptado do Octane).
- `deltablue.js` — propagação incremental de restrições lineares (implementação compacta).
- `raytrace.js` — traçado de raios com cena, sombras e reflexão (implementação compacta).
- `splay.js` — árvore splay com mutações e coleta (adaptado do Octane).
- `navier-stokes.js` — solver de fluidos 128×128 com checksum (adaptado do Octane).
- `baseline.json` — último baseline gravado por `--update-baseline`.
- `results/` — último resultado de cada benchmark (ignorado pelo git).

Cada script de CPU imprime `BENCH_MS <milissegundos>` medidos internamente com
`Date.now()`; o `xtask` mede o tempo externo para `startup.js` e valida a saída.

## Uso

```powershell
cargo xtask bench startup
cargo xtask bench richards
cargo xtask bench all --update-baseline
```

O xtask roda aquecimento, coleta amostras (5 para CPU, 15 para startup), usa a
mediana como valor principal e imprime a tabela `benchmark × engine`. Sem
`--update-baseline`, `bench/baseline.json` não é alterado; `--update-baseline`
exige `all` para manter o baseline completo.

## Invariantes

- Nenhum benchmark depende de `node_modules` ou de arquivos fora de `bench/`.
- A comparação usa sempre a mesma máquina e os mesmos scripts; o baseline registra
  a versão de cada motor.
- Otimizações só entram com benchmark antes/depois (`docs/AGENTS.MD`).
