// Servidor HTTP de benchmark. Roda em Node.js e no ATOM:
//   node bench/http.js
//   target/release/atom.exe bench/http.js
// GET / responde 200 com o corpo "Hello World".
var http = require("node:http");

var port = Number(process.env.PORT || 0);

var server = http.createServer(function (req, res) {
  if (req.method === "GET" && req.url === "/") {
    res.writeHead(200, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Hello World");
    return;
  }

  res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
  res.end("Not Found");
});

server.on("error", function (error) {
  console.error("http server error: " + (error && error.stack ? error.stack : error));
  process.exit(1);
});

server.listen(port, "127.0.0.1", function () {
  console.log("BENCH_READY:" + server.address().port);
});
