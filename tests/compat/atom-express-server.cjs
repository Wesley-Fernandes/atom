const express = require("express");

const app = express();
app.get("/ping", (req, res) => {
    res.json({ pong: true, server: "express" });
});

app.listen(0, "127.0.0.1", function () {
    console.log("ATOM_EXPRESS_READY:" + this.address().port);
});
