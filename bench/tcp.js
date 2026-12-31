// Servidor TCP de benchmark. Roda em Node.js e no ATOM:
//   node bench/tcp.js
//   target/release/atom.exe bench/tcp.js
// Protocolo: o cliente envia "PING" e recebe "OK" (2 bytes).
var net = require("node:net");

var port = Number(process.env.PORT || 0);

var server = net.createServer(function (socket) {
  socket.on("data", function () {
    socket.write("OK");
  });
});

server.on("error", function (error) {
  console.error("tcp server error: " + (error && error.stack ? error.stack : error));
  process.exit(1);
});

server.listen(port, "127.0.0.1", function () {
  console.log("BENCH_READY:" + server.address().port);
});
