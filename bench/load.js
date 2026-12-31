// Gerador de carga para os benchmarks de servidor (tcp, http, express).
// Roda em Node.js e inicia o servidor escolhido em Node.js ou no ATOM.
//
// Uso:
//   node bench/load.js [tcp|http|express|all]
//     [--engine node|atom|both]
//     [--connections 1,10]
//     [--duration 2000]   (ms por amostra)
//     [--runs 1]          (mediana de N execucoes)
//     [--timeout 5000]    (ms por requisicao)
//     [--json]
//
// O binario do ATOM pode ser escolhido com ATOM_BIN (padrao:
// target/release/atom.exe no Windows ou target/release/atom nos demais).
// Mede req/s, p50, p95, p99 e respostas por conexao. Qualquer resposta
// diferente da esperada gera "INVALID RESPONSE" e falha a execucao.
var child_process = require("node:child_process");
var http = require("node:http");
var net = require("node:net");
var path = require("node:path");

var ROOT = path.resolve(__dirname, "..");
var ATOM_BIN = process.env.ATOM_BIN || path.join(
  ROOT,
  "target",
  "release",
  process.platform === "win32" ? "atom.exe" : "atom"
);
var NODE_BIN = process.env.NODE_BIN || process.execPath;

function validateHttp(statusCode, body) {
  if (statusCode !== 200) {
    throw new Error("INVALID RESPONSE http: expected status 200, got " + statusCode);
  }
  if (body !== "Hello World") {
    throw new Error("INVALID RESPONSE http: expected body \"Hello World\", got " + JSON.stringify(body.slice(0, 120)));
  }
}

function validateExpress(statusCode, body) {
  if (statusCode !== 200) {
    throw new Error("INVALID RESPONSE express: expected status 200, got " + statusCode);
  }
  var parsed;
  try {
    parsed = JSON.parse(body);
  } catch (error) {
    throw new Error("INVALID RESPONSE express: invalid JSON " + JSON.stringify(body.slice(0, 120)));
  }
  if (parsed === null || typeof parsed !== "object" || parsed.pong !== true || parsed.server !== "express") {
    throw new Error("INVALID RESPONSE express: unexpected JSON " + JSON.stringify(body.slice(0, 120)));
  }
}

var SERVERS = {
  tcp: {
    script: "tcp.js",
    kind: "tcp",
  },
  http: {
    script: "http.js",
    kind: "http",
    requestPath: "/",
    validate: validateHttp,
  },
  express: {
    script: "express.js",
    kind: "http",
    requestPath: "/ping",
    validate: validateExpress,
  },
};

function usage() {
  console.log("Uso: node bench/load.js [tcp|http|express|all] [--engine node|atom|both]");
  console.log("       [--connections 1,10] [--duration ms] [--runs n] [--timeout ms] [--json]");
}

function fail(message) {
  console.error("load: " + message);
  process.exit(2);
}

function parsePositiveInt(name, value) {
  var parsed = Number(value);
  if (!Number.isInteger(parsed) || parsed <= 0) {
    fail(name + " must be a positive integer: " + value);
  }
  return parsed;
}

function parseConnections(value) {
  var parts = String(value).split(",");
  var result = [];
  for (var i = 0; i < parts.length; i++) {
    var part = parts[i].trim();
    if (!part) continue;
    var n = parsePositiveInt("--connections", part);
    if (result.indexOf(n) === -1) result.push(n);
  }
  if (result.length === 0) fail("--connections needs at least one value");
  return result;
}

function parseArgs(argv) {
  var opts = {
    targets: [],
    engine: "both",
    connections: [1, 10],
    durationMs: Number(process.env.BENCH_DURATION_MS || 2000),
    runs: Number(process.env.BENCH_RUNS || 1),
    timeoutMs: 5000,
    json: false,
  };
  var i = 0;
  function nextValue(flag) {
    if (i + 1 >= argv.length) fail("missing value for " + flag);
    i++;
    return argv[i];
  }
  while (i < argv.length) {
    var arg = argv[i];
    if (arg === "--help" || arg === "-h") {
      usage();
      process.exit(0);
    } else if (arg === "--json") {
      opts.json = true;
    } else if (arg === "--engine") {
      opts.engine = nextValue(arg);
    } else if (arg.indexOf("--engine=") === 0) {
      opts.engine = arg.slice("--engine=".length);
    } else if (arg === "--connections") {
      opts.connections = parseConnections(nextValue(arg));
    } else if (arg.indexOf("--connections=") === 0) {
      opts.connections = parseConnections(arg.slice("--connections=".length));
    } else if (arg === "--duration") {
      opts.durationMs = parsePositiveInt(arg, nextValue(arg));
    } else if (arg.indexOf("--duration=") === 0) {
      opts.durationMs = parsePositiveInt("--duration", arg.slice("--duration=".length));
    } else if (arg === "--runs") {
      opts.runs = parsePositiveInt(arg, nextValue(arg));
    } else if (arg.indexOf("--runs=") === 0) {
      opts.runs = parsePositiveInt("--runs", arg.slice("--runs=".length));
    } else if (arg === "--timeout") {
      opts.timeoutMs = parsePositiveInt(arg, nextValue(arg));
    } else if (arg.indexOf("--timeout=") === 0) {
      opts.timeoutMs = parsePositiveInt("--timeout", arg.slice("--timeout=".length));
    } else if (arg.charAt(0) === "-") {
      fail("unknown option: " + arg);
    } else {
      opts.targets.push(arg);
    }
    i++;
  }

  if (opts.targets.length === 0) opts.targets.push("all");
  var expanded = [];
  for (var t = 0; t < opts.targets.length; t++) {
    var target = opts.targets[t];
    if (target === "all") {
      var names = ["tcp", "http", "express"];
      for (var n = 0; n < names.length; n++) {
        if (expanded.indexOf(names[n]) === -1) expanded.push(names[n]);
      }
    } else if (SERVERS[target]) {
      if (expanded.indexOf(target) === -1) expanded.push(target);
    } else {
      fail("unknown server: " + target);
    }
  }
  opts.targets = expanded;

  if (opts.engine !== "node" && opts.engine !== "atom" && opts.engine !== "both") {
    fail("--engine must be node, atom or both");
  }
  if (!Number.isFinite(opts.durationMs) || opts.durationMs <= 0) {
    fail("--duration must be a positive number");
  }
  if (!Number.isInteger(opts.runs) || opts.runs <= 0) {
    fail("--runs must be a positive integer");
  }
  return opts;
}

function startServer(engine, serverName, config) {
  return new Promise(function (resolve, reject) {
    var command = engine === "atom" ? ATOM_BIN : NODE_BIN;
    var script = path.join(__dirname, config.script);
    var child = child_process.spawn(command, [script], {
      cwd: ROOT,
      stdio: ["ignore", "pipe", "pipe"],
      env: Object.assign({}, process.env),
    });
    var stdout = "";
    var stderr = "";
    var settled = false;
    var ready = /BENCH_READY:(\d+)/;

    function finish(error, port) {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (error) {
        try { child.kill(); } catch (_) {}
        reject(error);
      } else {
        resolve({ child: child, port: port });
      }
    }

    var timer = setTimeout(function () {
      finish(new Error(
        serverName + "/" + engine + " did not become ready in 20s\nstdout:\n" +
        stdout + "\nstderr:\n" + stderr
      ));
    }, 20000);

    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", function (chunk) {
      stdout += chunk;
      var match = ready.exec(stdout);
      if (match) finish(null, Number(match[1]));
    });
    child.stderr.on("data", function (chunk) {
      stderr += chunk;
    });
    child.on("error", function (error) {
      finish(new Error(
        serverName + "/" + engine + " failed to spawn (" + command + "): " +
        (error && error.message ? error.message : error) + "\nstderr:\n" + stderr
      ));
    });
    child.on("exit", function (code, signal) {
      if (!settled) {
        finish(new Error(
          serverName + "/" + engine + " exited before ready (code=" + code +
          ", signal=" + signal + ")\nstdout:\n" + stdout + "\nstderr:\n" + stderr
        ));
      }
    });
  });
}

function stopServer(child) {
  return new Promise(function (resolve) {
    if (!child || child.exitCode !== null) {
      resolve();
      return;
    }
    var timer = setTimeout(function () {
      try { child.kill(); } catch (_) {}
      resolve();
    }, 2000);
    child.once("exit", function () {
      clearTimeout(timer);
      resolve();
    });
    try {
      child.kill();
    } catch (_) {
      clearTimeout(timer);
      resolve();
    }
  });
}

function connectTcp(port, timeoutMs) {
  return new Promise(function (resolve, reject) {
    var socket = net.createConnection({ host: "127.0.0.1", port: port });
    var buffered = Buffer.alloc(0);
    var waiter = null;
    var connected = false;

    function deliver() {
      if (!waiter || buffered.length < 2) return;
      var current = waiter;
      waiter = null;
      var response = buffered.subarray(0, 2).toString("utf8");
      buffered = buffered.subarray(2);
      if (response === "OK") {
        current.resolve();
      } else {
        current.reject(new Error(
          "INVALID RESPONSE tcp: expected \"OK\", got " + JSON.stringify(response)
        ));
      }
    }

    function failPending(error) {
      if (waiter) {
        var current = waiter;
        waiter = null;
        current.reject(error);
      }
    }

    socket.setTimeout(timeoutMs, function () {
      socket.destroy(new Error("tcp request timed out after " + timeoutMs + "ms"));
    });
    socket.on("connect", function () {
      connected = true;
      resolve({
        socket: socket,
        ping: function () {
          return new Promise(function (done, failPing) {
            if (waiter) {
              failPing(new Error("tcp ping already in flight"));
              return;
            }
            waiter = { resolve: done, reject: failPing };
            socket.write("PING", function (error) {
              if (error && waiter) {
                var current = waiter;
                waiter = null;
                current.reject(error);
              }
            });
            deliver();
          });
        },
      });
    });
    socket.on("data", function (data) {
      buffered = Buffer.concat([buffered, data]);
      deliver();
    });
    socket.on("error", function (error) {
      failPending(error);
      if (!connected) reject(error);
    });
    socket.on("close", function () {
      var error = new Error("tcp connection closed");
      failPending(error);
      if (!connected) reject(error);
    });
  });
}

function requestHttp(port, agent, requestPath, validate, timeoutMs) {
  return new Promise(function (resolve, reject) {
    var request = http.get(
      {
        host: "127.0.0.1",
        port: port,
        path: requestPath,
        agent: agent,
      },
      function (response) {
        var chunks = [];
        response.on("data", function (chunk) {
          chunks.push(chunk);
        });
        response.on("end", function () {
          var body = Buffer.concat(chunks).toString("utf8");
          try {
            validate(response.statusCode, body);
            resolve();
          } catch (error) {
            reject(error);
          }
        });
        response.on("error", reject);
      }
    );
    request.setTimeout(timeoutMs, function () {
      request.destroy(new Error("HTTP request timed out after " + timeoutMs + "ms"));
    });
    request.on("error", reject);
  });
}

function percentile(sorted, fraction) {
  if (sorted.length === 0) return 0;
  var index = Math.ceil(sorted.length * fraction) - 1;
  if (index < 0) index = 0;
  if (index >= sorted.length) index = sorted.length - 1;
  return sorted[index];
}

function median(values) {
  if (values.length === 0) return 0;
  var sorted = values.slice().sort(function (a, b) { return a - b; });
  var mid = sorted.length >> 1;
  if (sorted.length & 1) return sorted[mid];
  return (sorted[mid - 1] + sorted[mid]) / 2;
}

function round(value, digits) {
  var factor = Math.pow(10, digits);
  return Math.round(value * factor) / factor;
}

async function loadTcp(port, concurrency, durationMs, timeoutMs) {
  var clients = [];
  try {
    for (var i = 0; i < concurrency; i++) {
      clients.push(await connectTcp(port, timeoutMs));
    }
  } catch (error) {
    for (var c = 0; c < clients.length; c++) {
      try { clients[c].socket.destroy(); } catch (_) {}
    }
    throw error;
  }

  var counts = [];
  for (var k = 0; k < concurrency; k++) counts.push(0);
  var latencies = [];
  var errors = [];
  var active = true;

  try {
    for (var w = 0; w < clients.length; w++) {
      await clients[w].ping();
    }

    var start = performance.now();
    var timer = setTimeout(function () { active = false; }, durationMs);
    var workers = clients.map(async function (client, index) {
      try {
        while (active) {
          var t0 = performance.now();
          await client.ping();
          latencies.push(performance.now() - t0);
          counts[index]++;
        }
      } catch (error) {
        errors.push(error);
        active = false;
      }
    });
    await Promise.all(workers);
    clearTimeout(timer);
    var elapsedMs = performance.now() - start;
    if (errors.length > 0) throw errors[0];
    return { elapsedMs: elapsedMs, counts: counts, latencies: latencies };
  } finally {
    for (var d = 0; d < clients.length; d++) {
      try { clients[d].socket.destroy(); } catch (_) {}
    }
  }
}

async function loadHttp(port, concurrency, durationMs, timeoutMs, requestPath, validate) {
  var agent = new http.Agent({
    keepAlive: true,
    maxSockets: concurrency,
    maxFreeSockets: concurrency,
  });
  var counts = [];
  for (var k = 0; k < concurrency; k++) counts.push(0);
  var latencies = [];
  var errors = [];
  var active = true;

  try {
    for (var w = 0; w < concurrency; w++) {
      await requestHttp(port, agent, requestPath, validate, timeoutMs);
    }

    var start = performance.now();
    var timer = setTimeout(function () { active = false; }, durationMs);
    var workers = [];
    for (var index = 0; index < concurrency; index++) {
      (function (workerIndex) {
        workers.push((async function () {
          try {
            while (active) {
              var t0 = performance.now();
              await requestHttp(port, agent, requestPath, validate, timeoutMs);
              latencies.push(performance.now() - t0);
              counts[workerIndex]++;
            }
          } catch (error) {
            errors.push(error);
            active = false;
          }
        })());
      })(index);
    }
    await Promise.all(workers);
    clearTimeout(timer);
    var elapsedMs = performance.now() - start;
    if (errors.length > 0) throw errors[0];
    return { elapsedMs: elapsedMs, counts: counts, latencies: latencies };
  } finally {
    agent.destroy();
  }
}

function toMetrics(sample) {
  var sorted = sample.latencies.slice().sort(function (a, b) { return a - b; });
  var totalRequests = 0;
  for (var i = 0; i < sample.counts.length; i++) totalRequests += sample.counts[i];
  return {
    requests: totalRequests,
    requestsPerSecond: Math.round((totalRequests * 1000) / sample.elapsedMs),
    p50Ms: round(percentile(sorted, 0.5), 3),
    p95Ms: round(percentile(sorted, 0.95), 3),
    p99Ms: round(percentile(sorted, 0.99), 3),
    responsesPerConnection: sample.counts.slice(),
  };
}

function aggregate(engine, serverName, connections, runs) {
  function field(name) {
    return median(runs.map(function (run) { return run[name]; }));
  }
  var responses = [];
  for (var i = 0; i < connections; i++) {
    responses.push(Math.round(median(runs.map(function (run) {
      return run.responsesPerConnection[i];
    }))));
  }
  return {
    engine: engine,
    server: serverName,
    connections: connections,
    runs: runs.length,
    requestsPerSecond: Math.round(field("requestsPerSecond")),
    p50Ms: round(field("p50Ms"), 3),
    p95Ms: round(field("p95Ms"), 3),
    p99Ms: round(field("p99Ms"), 3),
    responsesPerConnection: responses,
  };
}

function formatRecord(record) {
  return (
    record.server + " " + record.engine +
    " c=" + record.connections +
    " req/s=" + record.requestsPerSecond +
    " p50=" + record.p50Ms.toFixed(3) + "ms" +
    " p95=" + record.p95Ms.toFixed(3) + "ms" +
    " p99=" + record.p99Ms.toFixed(3) + "ms" +
    " resp/conn=[" + record.responsesPerConnection.join(",") + "]" +
    " runs=" + record.runs
  );
}

async function runTarget(serverName, engine, opts) {
  var config = SERVERS[serverName];
  var server = await startServer(engine, serverName, config);
  try {
    for (var c = 0; c < opts.connections.length; c++) {
      var concurrency = opts.connections[c];
      var samples = [];
      for (var r = 0; r < opts.runs; r++) {
        var sample;
        if (config.kind === "tcp") {
          sample = await loadTcp(server.port, concurrency, opts.durationMs, opts.timeoutMs);
        } else {
          sample = await loadHttp(
            server.port,
            concurrency,
            opts.durationMs,
            opts.timeoutMs,
            config.requestPath,
            config.validate
          );
        }
        samples.push(toMetrics(sample));
      }
      var record = aggregate(engine, serverName, concurrency, samples);
      if (opts.json) {
        console.log(JSON.stringify(record));
      } else {
        console.log(formatRecord(record));
      }
    }
  } finally {
    await stopServer(server.child);
  }
}

async function main() {
  var opts = parseArgs(process.argv.slice(2));
  var engines = opts.engine === "both" ? ["node", "atom"] : [opts.engine];
  for (var e = 0; e < engines.length; e++) {
    for (var t = 0; t < opts.targets.length; t++) {
      await runTarget(opts.targets[t], engines[e], opts);
    }
  }
}

main().catch(function (error) {
  console.error("load error: " + (error && error.message ? error.message : error));
  process.exitCode = 1;
});
