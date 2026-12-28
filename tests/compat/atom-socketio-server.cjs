const http = require("node:http");
const { Server } = require("socket.io");

const server = http.createServer();
const io = new Server(server);

io.engine.on("connection_error", (error) => {
    console.error("ATOM_ENGINE_ERROR:" + error.code + ":" + error.message + ":" + error.context?.message);
});
io.on("connection", (socket) => {
    socket.on("echo", (data) => {
        socket.emit("echo", data);
    });
});

server.listen(0, "127.0.0.1", () => {
    console.log("ATOM_SOCKETIO_READY:" + server.address().port);
});
