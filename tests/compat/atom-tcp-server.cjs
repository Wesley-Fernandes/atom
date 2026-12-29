const net = require("node:net");

const server = net.createServer((socket) => {
    socket.on("data", () => {
        socket.write("OK");
    });
});

server.listen(0, "127.0.0.1", function () {
    console.log("ATOM_TCP_READY:" + this.address().port);
});
