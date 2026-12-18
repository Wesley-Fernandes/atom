// Benchmark de startup do ATOM: trabalho minimo para medir inicializacao do processo.
(function () {
  var sum = 0;
  for (var i = 0; i < 1000; i++) {
    sum += i;
  }
  if (sum !== 499500) {
    throw new Error("startup: soma invalida");
  }
  var out = "BENCH_OK startup";
  if (typeof console !== "undefined") {
    console.log(out);
  } else if (typeof print === "function") {
    print(out);
  }
})();
