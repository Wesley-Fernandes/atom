const Koa = require("koa");

const app = new Koa();
app.use(async (ctx) => {
    if (ctx.path === "/ping") {
        ctx.body = { pong: true, server: "koa" };
    } else {
        ctx.status = 404;
    }
});

app.listen(0, "127.0.0.1", function () {
    console.log("ATOM_KOA_READY:" + this.address().port);
});
