// Servidor Express de benchmark. Roda em Node.js e no ATOM:
//   node bench/express.js
//   target/release/atom.exe bench/express.js
// Depende de express instalado em tests/compat/node_modules (npm ci em tests/compat).
// GET /ping responde 200 com JSON {"pong":true,"server":"express"}.
// Caminho explicito: no ATOM, `require("express")` a partir de bench/ pode
// resolver para o proprio bench/express.js (fallback de modulo relativo).
var express = require("../tests/compat/node_modules/express");

var port = Number(process.env.PORT || 0);
var app = express();

app.get("/ping", function (req, res) {
  res.json({ pong: true, server: "express" });
});

var server = app.listen(port, "127.0.0.1", function () {
  console.log("BENCH_READY:" + server.address().port);
});

server.on("error", function (error) {
  console.error("express server error: " + (error && error.stack ? error.stack : error));
  process.exit(1);
});
