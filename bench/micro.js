// Microbenchmarks de operacoes basicas.
// O mesmo arquivo roda em Node.js e no ATOM:
//   node bench/micro.js
//   target/release/atom.exe bench/micro.js
// Imprime uma linha por operacao: "<nome> <ns por operacao> ns/op".

globalThis.__microGlobal = 13;
globalThis.__microSink = 0;

function callTarget(x) {
  return x + 1;
}

function makeClosure() {
  var x = 1;
  return function () {
    x = (x + 1) | 0;
    return x;
  };
}

function Point(x) {
  this.x = x;
  this.y = x + 1;
}

var methodObj = {
  inc: function (x) {
    return x + 1;
  },
};

var ownObj = { x: 7 };
var inheritedProto = { x: 11 };
var inheritedObj = Object.create(inheritedProto);
inheritedObj.y = 2;
var closure = makeClosure();
var lowerWords = ["Hello World ABC", "Outro Texto XYZ"];

function caseEmptyLoop(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + 1) | 0;
  }
  return sum;
}

function caseCall(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + callTarget(i)) | 0;
  }
  return sum;
}

function caseMethod(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + methodObj.inc(i)) | 0;
  }
  return sum;
}

function caseClosure(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + closure()) | 0;
  }
  return sum;
}

function caseObjectLiteral(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    var o = { x: i, y: i + 1 };
    sum = (sum + o.x) | 0;
  }
  return sum;
}

function caseNew(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    var p = new Point(i);
    sum = (sum + p.x) | 0;
  }
  return sum;
}

function caseOwnProperty(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + ownObj.x) | 0;
  }
  return sum;
}

function caseInheritedProperty(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + inheritedObj.x) | 0;
  }
  return sum;
}

function caseGlobal(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + __microGlobal) | 0;
  }
  return sum;
}

function caseMathFloor(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    sum = (sum + Math.floor(i * 0.75 + 0.5)) | 0;
  }
  return sum;
}

function caseConcat(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    var t = "item-" + i;
    sum = (sum + t.length) | 0;
  }
  return sum;
}

function caseToLowerCase(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    var lower = lowerWords[i & 1].toLowerCase();
    sum = (sum + lower.length) | 0;
  }
  return sum;
}

function caseBufferFrom(n) {
  var sum = 0;
  for (var i = 0; i < n; i++) {
    var b = Buffer.from("hello");
    sum = (sum + b.length) | 0;
  }
  return sum;
}

var cases = [
  ["empty-loop", caseEmptyLoop],
  ["call", caseCall],
  ["method", caseMethod],
  ["closure", caseClosure],
  ["object-literal", caseObjectLiteral],
  ["new", caseNew],
  ["own-property", caseOwnProperty],
  ["inherited-property", caseInheritedProperty],
  ["global", caseGlobal],
  ["math-floor", caseMathFloor],
  ["concat", caseConcat],
  ["tolowercase", caseToLowerCase],
  ["buffer-from", caseBufferFrom],
];

var TARGET_NS = 20000000; // 20 ms por amostra
var MAX_ITERS = 20000000;
var WARMUP_RUNS = 2;
var SAMPLES = 5;

function nowNs() {
  if (typeof process !== "undefined" && process.hrtime && process.hrtime.bigint) {
    return Number(process.hrtime.bigint());
  }
  return Date.now() * 1000000;
}

function padRight(s, width) {
  while (s.length < width) s += " ";
  return s;
}

function median(values) {
  var sorted = values.slice().sort(function (a, b) { return a - b; });
  var mid = sorted.length >> 1;
  if (sorted.length & 1) return sorted[mid];
  return (sorted[mid - 1] + sorted[mid]) / 2;
}

function measure(name, fn) {
  var n = 1;
  var iterations = 0;
  var elapsed = 0;

  // Calibracao: encontra n para uma amostra de ~TARGET_NS.
  // As primeiras execucoes tambem servem de aquecimento.
  while (true) {
    iterations++;
    var t0 = nowNs();
    globalThis.__microSink = fn(n);
    elapsed = nowNs() - t0;
    if (elapsed >= TARGET_NS || n >= MAX_ITERS) break;
    var factor;
    if (elapsed <= 0) {
      factor = 8;
    } else {
      factor = Math.ceil(TARGET_NS / elapsed);
      if (factor < 2) factor = 2;
      if (factor > 8) factor = 8;
    }
    n = Math.min(MAX_ITERS, n * factor);
  }

  // Aquecimento adicional com o tamanho final.
  for (var w = 0; w < WARMUP_RUNS; w++) {
    globalThis.__microSink = fn(n);
  }

  var samples = [];
  for (var s = 0; s < SAMPLES; s++) {
    var start = nowNs();
    globalThis.__microSink = fn(n);
    var dt = nowNs() - start;
    samples.push(dt / n);
  }

  var nsPerOp = median(samples);
  console.log(padRight(name, 22) + nsPerOp.toFixed(2) + " ns/op");
}

for (var c = 0; c < cases.length; c++) {
  measure(cases[c][0], cases[c][1]);
}
