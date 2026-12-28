const http = require("atom:http");
const WebSocket = require("ws");

const server = http.createServer((_req, res) => {
    res.writeHead(404);
    res.end();
});
const wss = new WebSocket.Server({ server });

wss.on("error", (error) => console.error("ATOM_WSS_ERROR:" + error.message));
wss.on("connection", (socket) => {
    socket.on("error", (error) => console.error("ATOM_WS_SOCKET_ERROR:" + error.message));
    socket.on("message", (data, isBinary) => {
        socket.send(data, { binary: isBinary });
    });
});

server.listen(0, "127.0.0.1", () => {
    console.log("ATOM_WS_READY:" + server.address().port);
});
