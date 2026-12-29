// Runner de benchmark: roda cada .ts em node, atom e bun e regrava metrics.json.
//
// Uso:
//   node bench.mjs                    # node + atom + bun, todos os benchmarks
//   node bench.mjs --only atom,bun    # apenas alguns runtimes
//   node bench.mjs --bench calculate  # apenas alguns benchmarks (por arquivo ou título)
//   node bench.mjs --repeat 3         # repete cada execução e usa a mediana
//   node bench.mjs --timeout 600000   # tempo máximo por execução, em ms
//
// O binário do atom vem de ATOM_BIN ou, na falta dele, de target/release/atom
// (com fallback para target/debug/atom).

import { execFileSync, spawn } from "node:child_process";
import { existsSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..", "..");
const METRICS_PATH = path.join(HERE, "metrics.json");
const PROGRESS_PATH = path.join(HERE, "progress.json");

const BENCHMARKS = [
  {
    file: "calculate.ts",
    title: "Cálculo puro (CPU / JIT / bytecode)",
    description: "Isola o laço e a matemática sem o custo do terminal.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "alocation.ts",
    title: "Alocação de objetos e GC",
    description: "Mede pressão no heap, criação de objetos curtos e garbage collector.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "strings.ts",
    title: "Strings e template literals",
    description: "Testa concatenação, interpolação e string interning sem jogar tudo no stdout.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "recursion.ts",
    title: "Recursão e call stack",
    description: "Mede profundidade de pilha, frames e chamadas de função.",
    resultPattern: /^Fib\(35\):\s*(.+)$/m,
  },
  {
    file: "array.ts",
    title: "Arrays e mutação",
    description: "Avalia acesso indexado, push e leitura sequencial.",
    resultPattern: /^Soma:\s*(.+)$/m,
  },
  {
    file: "buffer.ts",
    title: "Escrita em buffer / log em lote",
    description: "Compara console.log linha a linha vs. acumular antes de imprimir.",
    resultPattern: /^(\d+)$/m,
  },
  {
    file: "loop.ts",
    title: "Loop com console.log (I/O)",
    description: "Mede throughput de loop combinado com I/O de terminal.",
    resultPattern: /rodou (\d+) vez\.\.\./g,
  },
  {
    file: "requests.ts",
    title: "Servidor HTTP (boot até o listen)",
    description: "Mede o tempo até o servidor HTTP aceitar conexões via node:http.",
    mode: "boot",
    readyPattern: /Server is running|listening/i,
    resultPattern: /port (\d+)/,
    timeout: 30000,
  },
  {
    file: "map.ts",
    title: "Map/Set (tabelas hash)",
    description: "Inserção, lookup e iteração em Map e Set.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "json.ts",
    title: "JSON (serialização)",
    description: "Serialize e parse repetidos de objetos aninhados.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "regexp.ts",
    title: "RegExp (captura de grupos)",
    description: "Busca com expressão regular e extração de grupos.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "sort.ts",
    title: "Ordenação (Array.sort)",
    description: "Sorting numérico de arrays de inteiros.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "class.ts",
    title: "Classes (instanciação e métodos)",
    description: "Criação de objetos com class, propriedades e chamadas de método.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "property.ts",
    title: "Inline cache de propriedades",
    description: "Leitura e escrita repetidas em uma propriedade named de shape estável.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "math.ts",
    title: "Math (trigonometria e potência)",
    description: "Funções matemáticas em ponto flutuante.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "bigint.ts",
    title: "BigInt (inteiros arbitrários)",
    description: "Aritmética de BigInt além de 2^53.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "typedarray.ts",
    title: "TypedArray (inteiros 32 bits)",
    description: "Escrita e soma em Uint32Array.",
    resultPattern: /^Soma:\s*(.+)$/m,
  },
  {
    file: "promise.ts",
    title: "Promises (encadeamento serial)",
    description: "await de Promise.resolve em sequência.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "generator.ts",
    title: "Generators (iteração yield)",
    description: "Funções geradoras iteradas com for...of.",
    resultPattern: /^Resultado:\s*(.+)$/m,
  },
  {
    file: "spread.ts",
    title: "Spread e desestruturação",
    description: "Espalhamento de objetos/arrays e destructuring.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
  {
    file: "functional.ts",
    title: "Funcional (filter/map/reduce)",
    description: "Cadeias de filter, map e reduce.",
    resultPattern: /^Checksum:\s*(.+)$/m,
  },
];

const RUNTIME_ORDER = ["node", "atom", "bun"];

function parseArgs(argv) {
  const opts = { only: null, bench: null, repeat: 1, timeout: 600000 };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const next = () => {
      const value = argv[++i];
      if (value === undefined) fail(`falta valor para ${arg}`);
      return value;
    };
    if (arg === "--only") opts.only = next().split(",").map(s => s.trim()).filter(Boolean);
    else if (arg === "--bench") opts.bench = next().split(",").map(s => s.trim()).filter(Boolean);
    else if (arg === "--repeat") opts.repeat = Math.max(1, Number(next()) || 1);
    else if (arg === "--timeout") opts.timeout = Math.max(1000, Number(next()) || 600000);
    else if (arg === "--help" || arg === "-h") {
      console.log(
        [
          "uso: node bench.mjs [--only node,atom,bun] [--bench <arquivo|título>] [--repeat N] [--timeout ms]",
          "",
          "benchmarks:",
          ...BENCHMARKS.map(b => `  ${b.file.padEnd(14)} ${b.title}`),
        ].join("\n")
      );
      process.exit(0);
    } else fail(`opção desconhecida: ${arg}`);
  }
  return opts;
}

function fail(message) {
  console.error(`bench: ${message}`);
  process.exit(1);
}

function parseVersion(text) {
  const match = /v?(\d+)\.(\d+)\.(\d+)/.exec(text || "");
  return match ? { major: Number(match[1]), minor: Number(match[2]), raw: match[0] } : null;
}

function atomBinary() {
  const candidates = [
    process.env.ATOM_BIN,
    path.join(ROOT, "target", "release", "atom.exe"),
    path.join(ROOT, "target", "release", "atom"),
    path.join(ROOT, "target", "debug", "atom.exe"),
    path.join(ROOT, "target", "debug", "atom"),
  ].filter(Boolean);
  return candidates.find(candidate => existsSync(candidate)) ?? null;
}

function resolveRuntimes(only) {
  const runtimes = [];
  const wanted = id => !only || only.includes(id);

  if (wanted("node")) {
    const version = parseVersion(process.version);
    if (!version) {
      warn("node: versão não identificada; ignorado");
    } else if (version.major < 22 || (version.major === 22 && version.minor < 6)) {
      warn(`node ${version.raw} não executa TypeScript nativamente; ignorado (use >= 22.6)`);
    } else {
      // O ATOM ainda roda no interpretador (o JIT baseline cobre poucos
      // opcodes); a base justa neste estágio é o Node sem JIT (node --jitless).
      // Use BENCH_NODE_JIT=1 para medir com o JIT do V8.
      const flags = [];
      if (process.env.BENCH_NODE_JIT !== "1") flags.push("--jitless");
      if (version.major === 22) flags.push("--experimental-strip-types");
      const suffix = flags.includes("--jitless") ? " (--jitless)" : "";
      runtimes.push({
        id: "node",
        program: process.execPath,
        args: flags,
        version: `${process.version}${suffix}`,
      });
    }
  }

  if (wanted("atom")) {
    const bin = atomBinary();
    if (bin) runtimes.push({ id: "atom", program: bin, args: [], version: "binário local" });
    else warn("atom: binário não encontrado (defina ATOM_BIN ou rode `cargo build --release`)");
  }

  if (wanted("bun")) {
    const bin = which("bun");
    if (bin) runtimes.push({ id: "bun", program: bin, args: [], version: bunVersion(bin) });
    else warn("bun: não encontrado no PATH");
  }

  return runtimes.sort((a, b) => RUNTIME_ORDER.indexOf(a.id) - RUNTIME_ORDER.indexOf(b.id));
}

function which(program) {
  const pathEntries = (process.env.PATH || process.env.Path || "").split(path.delimiter).filter(Boolean);
  const names = process.platform === "win32" ? [`${program}.exe`, `${program}.cmd`, program] : [program];
  for (const dir of pathEntries) {
    for (const name of names) {
      const candidate = path.join(dir, name);
      if (existsSync(candidate)) return candidate;
    }
  }
  return null;
}

function bunVersion(bin) {
  try {
    return execFileSync(bin, ["--version"], { encoding: "utf8" }).trim();
  } catch {
    return "desconhecida";
  }
}

let warned = new Set();
function warn(message) {
  if (warned.has(message)) return;
  warned.add(message);
  console.warn(`bench: ${message}`);
}

function parseInternalMs(stdout) {
  let last = null;
  for (const match of stdout.matchAll(/Tempo de execu[çc][ãa]o:\s*([\d.,]+)\s*ms/gi)) last = match;
  if (!last) return null;
  const value = Number(String(last[1]).replace(",", "."));
  return Number.isFinite(value) ? value : null;
}

function parseResult(stdout, pattern) {
  if (!pattern) return null;
  const re = new RegExp(pattern.source, pattern.flags.includes("g") ? pattern.flags : `${pattern.flags}g`);
  let last = null;
  for (const match of stdout.matchAll(re)) last = match;
  if (!last) return null;
  const raw = String(last[1] ?? last[0]).trim();
  return /^-?\d+(\.\d+)?$/.test(raw) ? Number(raw) : raw;
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const n = sorted.length;
  if (n === 0) return null;
  return n % 2 === 0 ? (sorted[n / 2 - 1] + sorted[n / 2]) / 2 : sorted[(n - 1) / 2];
}

// Executa o arquivo uma vez e devolve stdout, stderr, status e tempo de parede.
function runOnce(runtime, bench, timeout) {
  return new Promise(resolve => {
    // node --jitless não carrega o strip de TS (amaro usa WebAssembly, que o
    // jitless desliga). Este processo Node normal faz o strip e passa um .mjs
    // temporário para o filho sem JIT.
    let target = bench.file;
    let tempFile = null;
    if (runtime.id === "node" && runtime.args.includes("--jitless") && bench.file.endsWith(".ts")) {
      const source = readFileSync(path.join(HERE, bench.file), "utf8");
      // Silencia o ExperimentalWarning de `stripTypeScriptTypes` no stdout.
      const emitWarning = process.emitWarning;
      process.emitWarning = () => {};
      let js;
      try {
        js = stripTypeScriptTypes(source, { mode: "strip" });
      } finally {
        process.emitWarning = emitWarning;
      }
      tempFile = path.join(
        os.tmpdir(),
        `atom-bench-${process.pid}-${Date.now()}-${bench.file.replace(/[^\w.-]/g, "_")}.mjs`
      );
      writeFileSync(tempFile, js, "utf8");
      target = tempFile;
    }
    const started = performance.now();
    const child = spawn(runtime.program, [...runtime.args, target], {
      cwd: HERE,
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    });

    let stdout = "";
    let stderr = "";
    let readyAt = null;
    let settled = false;
    let timer = null;

    const elapsed = () => Math.round(performance.now() - started);

    const finish = payload => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      if (tempFile) {
        try {
          unlinkSync(tempFile);
        } catch {
          // arquivo temporário já removido
        }
      }
      resolve({ stdout, stderr, ...payload });
    };

    timer = setTimeout(() => {
      kill(child);
      finish({ timedOut: true, wallTime: elapsed(), readyAt });
    }, timeout);

    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");

    child.stdout.on("data", chunk => {
      stdout += chunk;
      if (bench.mode === "boot" && readyAt === null && bench.readyPattern.test(stdout)) {
        readyAt = elapsed();
        kill(child);
      }
    });
    child.stderr.on("data", chunk => {
      stderr += chunk;
    });

    child.on("error", err => finish({ spawnError: err.message, wallTime: elapsed() }));
    child.on("close", code => finish({ code, wallTime: elapsed(), readyAt }));
  });
}

function kill(child) {
  if (child.exitCode !== null || child.killed) return;
  if (process.platform === "win32") {
    spawn("taskkill", ["/pid", String(child.pid), "/t", "/f"], { stdio: "ignore", windowsHide: true });
  } else {
    child.kill("SIGTERM");
  }
}

async function measure(runtime, bench, opts) {
  const timeout = bench.mode === "boot" ? Math.min(bench.timeout ?? opts.timeout, opts.timeout) : opts.timeout;
  const samples = [];
  let last = null;

  for (let attempt = 0; attempt < opts.repeat; attempt++) {
    // Benchmark de boot só roda uma vez: repetir abriria outra porta e inflaria a espera.
    if (bench.mode === "boot" && attempt > 0) break;
    last = await runOnce(runtime, bench, timeout);
    if (last.spawnError) break;
    const value = sampleMs(bench, last);
    if (value === null) break;
    samples.push(value);
  }

  const failure = describeFailure(bench, last);
  if (failure) return failure;

  return {
    durationMs: median(samples),
    samples,
    result: parseResult(last.stdout, bench.resultPattern),
  };
}

function sampleMs(bench, run) {
  if (run.spawnError) return null;
  if (bench.mode === "boot") return run.readyAt;
  return parseInternalMs(run.stdout) ?? null;
}

function describeFailure(bench, run) {
  if (!run) return { error: "nenhuma execução concluída" };
  if (run.spawnError) return { error: `falha ao iniciar: ${run.spawnError}` };
  if (bench.mode === "boot") {
    if (run.readyAt !== null) return null;
    return {
      error: run.timedOut ? "timeout aguardando o servidor subir" : `servidor não subiu (exit ${run.code})`,
      stderr: tail(run.stderr),
    };
  }
  if (run.timedOut) return { error: "timeout", stderr: tail(run.stderr) };
  if (run.code !== 0) return { error: `exit ${run.code}`, stderr: tail(run.stderr) };
  if (parseInternalMs(run.stdout) === null) return { error: "saída sem 'Tempo de execução'", stderr: tail(run.stderr) };
  return null;
}

function tail(text, lines = 3) {
  const trimmed = (text || "").trim();
  if (!trimmed) return undefined;
  return trimmed.split(/\r?\n/).slice(-lines).join("\n");
}

function entryFor(bench, outcome) {
  const entry = { title: bench.title, description: bench.description };
  if (outcome.error) {
    entry.execution_time = null;
    entry.result = null;
    entry.error = outcome.error;
    if (outcome.stderr) entry.stderr = outcome.stderr;
  } else {
    entry.execution_time = outcome.durationMs;
    entry.result = outcome.result;
    if (outcome.samples.length > 1) entry.samples = outcome.samples;
  }
  return entry;
}

function writeJson(file, value) {
  writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`, "utf8");
}

// Estado observável pelo dashboard (index.html) enquanto os testes rodam.
function makeProgress(runtimes, total) {
  const now = new Date().toISOString();
  return {
    running: true,
    startedAt: now,
    updatedAt: now,
    finishedAt: null,
    aborted: false,
    runtimes: runtimes.map(runtime => ({ id: runtime.id, version: runtime.version })),
    runtime: null,
    benchmark: null,
    completed: 0,
    total,
    percent: 0,
    elapsedMs: 0,
    lastResult: null,
  };
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));

  const benches = BENCHMARKS.filter(bench => {
    if (!opts.bench) return true;
    return opts.bench.some(needle => bench.file.startsWith(needle) || bench.title.toLowerCase().includes(needle.toLowerCase()));
  });
  if (!benches.length) fail(`nenhum benchmark corresponde a ${opts.bench.join(", ")}`);
  if (opts.only) {
    const unknown = opts.only.filter(id => !RUNTIME_ORDER.includes(id));
    if (unknown.length) fail(`runtime desconhecido: ${unknown.join(", ")} (use ${RUNTIME_ORDER.join(", ")})`);
  }

  const runtimes = resolveRuntimes(opts.only);
  if (!runtimes.length) fail("nenhum runtime disponível");
  if (!runtimes.some(runtime => runtime.id === "atom") && !opts.only) {
    warn("resultados sem atom: o metrics.json ficará apenas com os runtimes disponíveis");
  }

  const data = {
    createdAt: new Date().toISOString(),
    runtimes: Object.fromEntries(runtimes.map(runtime => [runtime.id, runtime.version])),
  };

  const startedAt = Date.now();
  const total = runtimes.length * benches.length;
  const progress = makeProgress(runtimes, total);
  const tick = patch => {
    Object.assign(progress, patch);
    progress.elapsedMs = Date.now() - startedAt;
    progress.percent = total === 0 ? 0 : Math.round((progress.completed / total) * 1000) / 10;
    progress.updatedAt = new Date().toISOString();
    writeJson(PROGRESS_PATH, progress);
  };
  const finishProgress = aborted => {
    Object.assign(progress, {
      running: false,
      aborted,
      runtime: null,
      benchmark: null,
      finishedAt: new Date().toISOString(),
    });
    tick({});
  };

  // Um Ctrl+C no meio do run não deixa o dashboard preso em "rodando".
  for (const signal of ["SIGINT", "SIGTERM"]) {
    process.on(signal, () => {
      finishProgress(true);
      process.exit(130);
    });
  }

  writeJson(METRICS_PATH, data);
  tick({});

  for (const runtime of runtimes) {
    data[runtime.id] = [];
    console.log(`\n==> ${runtime.id} (${runtime.version})`);
    for (const bench of benches) {
      tick({ runtime: runtime.id, benchmark: { file: bench.file, title: bench.title } });
      const outcome = await measure(runtime, bench, opts);
      const entry = entryFor(bench, outcome);
      data[runtime.id].push(entry);

      progress.completed += 1;
      progress.lastResult = {
        runtime: runtime.id,
        file: bench.file,
        execution_time: entry.execution_time,
        error: entry.error ?? null,
      };
      writeJson(METRICS_PATH, data);
      tick({});

      const label = `${bench.file.padEnd(14)}`;
      if (outcome.error) {
        console.log(`  ${label} falhou: ${outcome.error}`);
      } else {
        const extras = outcome.samples.length > 1 ? ` (amostras: ${outcome.samples.join(", ")}ms)` : "";
        console.log(`  ${label} ${outcome.durationMs} ms${extras}`);
      }
    }
  }

  finishProgress(false);
  writeJson(METRICS_PATH, data);
  console.log(`\nmetrics.json atualizado em ${METRICS_PATH}`);
}

await main();
