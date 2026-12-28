const fastify = require("fastify")({ logger: false });

fastify.get("/ping", async () => ({ pong: true, server: "fastify" }));

fastify.listen({ host: "127.0.0.1", port: 0 })
    .then(() => {
        console.log("ATOM_FASTIFY_READY:" + fastify.server.address().port);
    })
    .catch((error) => {
        console.error("ATOM_FASTIFY_ERROR:" + error.message);
        process.exitCode = 1;
    });
