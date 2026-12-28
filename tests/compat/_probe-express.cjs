const express = require("express");
const path = require("node:path");

const app = express();
app.disable("x-powered-by");

app.use((req, res, next) => {
    res.setHeader("x-probe-mw", "1");
    next();
});

app.use(express.json());
app.use(express.urlencoded({ extended: false }));
app.use("/static", express.static(path.join(__dirname, "_probe-public")));

app.get("/ping", (req, res) => {
    res.json({ pong: true, server: "express" });
});

app.post("/json", (req, res) => {
    res.json({ received: req.body, contentType: req.headers["content-type"] });
});

app.post("/form", (req, res) => {
    res.json({ received: req.body });
});

app.post("/raw", express.raw({ type: "*/*", limit: "1mb" }), (req, res) => {
    res.json({ length: req.body.length, hex: req.body.toString("hex") });
});

app.get("/cookie", (req, res) => {
    res.cookie("probe", "ok", { path: "/" });
    res.json({ cookie: req.headers.cookie || null });
});

app.get("/router", express.Router().get("/item", (req, res) => {
    res.json({ router: true });
}), (req, res) => res.json({ router: true }));

app.get("/boom", (req, res, next) => {
    next(new Error("probe boom"));
});

app.use((err, req, res, next) => {
    res.status(500).json({ error: err.message });
});

app.listen(0, "127.0.0.1", function () {
    console.log("PROBE_READY:" + this.address().port);
});
