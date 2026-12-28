import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import WebSocket, { WebSocketServer } from "ws";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const atom = process.env.ATOM_BIN || path.join(root, "target", "debug", "atom.exe");

function waitForReady(child, prefix, timeoutMs = 10000) {
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("Timed out waiting for " + prefix)), timeoutMs);
        let pending = "";
        const cleanup = () => {
            clearTimeout(timer);
            child.stdout.off("data", onData);
            child.off("error", onError);
            child.off("exit", onExit);
        };
        const onData = (chunk) => {
            pending += chunk;
            const lines = pending.split(/\r?\n/);
            pending = lines.pop();
            for (const line of lines) {
                if (line.startsWith(prefix)) {
                    cleanup();
                    resolve(Number(line.slice(prefix.length)));
                    return;
                }
            }
        };
        const onError = (error) => {
            cleanup();
            reject(error);
        };
        const onExit = (code) => {
            cleanup();
            reject(new Error("ATOM exited before readiness with code " + code));
        };
        child.stdout.on("data", onData);
        child.on("error", onError);
        child.on("exit", onExit);
    });
}

function waitForExit(child, timeoutMs = 10000) {
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("Timed out waiting for ATOM exit")), timeoutMs);
        child.once("exit", (code) => {
            clearTimeout(timer);
            resolve(code);
        });
    });
}

async function stopChild(child) {
    if (child.exitCode !== null) return;
    child.kill();
    await new Promise((resolve) => child.once("exit", resolve));
}

async function atomServerAcceptsWsPackageClient() {
    console.log("checking ws package client -> ATOM server");
    const child = spawn(atom, [path.join(here, "atom-ws-server.cjs")], {
        cwd: here,
        stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    try {
        const port = await waitForReady(child, "ATOM_WS_READY:");
        const client = new WebSocket("ws://127.0.0.1:" + port + "/echo");
        const result = await new Promise((resolve, reject) => {
            const timer = setTimeout(() => reject(new Error("WebSocket echo timed out")), 5000);
            let sentBinary = false;
            client.once("open", () => client.send("hello from npm ws"));
            const onMessage = (data, isBinary) => {
                if (!sentBinary) {
                    if (data.toString() !== "hello from npm ws" || isBinary) {
                        clearTimeout(timer);
                        reject(new Error("Text echo mismatch"));
                        client.off("message", onMessage);
                        client.close();
                        return;
                    }
                    sentBinary = true;
                    client.send(Buffer.from([0, 0x7f, 0xff]));
                    return;
                }
                clearTimeout(timer);
                client.off("message", onMessage);
                client.close();
                resolve([data.toString("hex"), isBinary]);
            };
            client.on("message", onMessage);
            client.on("error", (error) => {
                clearTimeout(timer);
                console.error("WS package client error:", error.message);
                reject(error);
            });
        }).catch((error) => {
            throw new Error(error.message + "\nATOM stdout:\n" + stdout + "\nATOM stderr:\n" + stderr);
        });
        assert.deepEqual(result, ["007fff", true]);
    } finally {
        await stopChild(child);
    }
}

async function atomWebSocketClientConnectsToWsPackage() {
    console.log("checking ATOM WebSocket client -> ws package server");
    const peer = new WebSocketServer({ host: "127.0.0.1", port: 0 });
    peer.on("error", (error) => console.error("NODE_WS_SERVER_ERROR:" + error.message));
    await new Promise((resolve) => peer.once("listening", resolve));
    const port = peer.address().port;
    peer.on("connection", (socket) => {
        socket.on("error", (error) => console.error("NODE_WS_SOCKET_ERROR:" + error.message));
        socket.on("message", (data, isBinary) => socket.send(data, { binary: isBinary }));
    });

    const source = `
        const ws = new WebSocket("ws://127.0.0.1:${port}/echo");
        let sentBinary = false;
        ws.on("open", () => ws.send("hello from atom"));
        ws.on("message", (data, isBinary) => {
            if (!sentBinary) {
                if (data !== "hello from atom" || isBinary) {
                    console.error("ATOM_WS_TEXT_MISMATCH");
                    ws.close();
                    return;
                }
                sentBinary = true;
                ws.send(Buffer.from([0, 0x7f, 0xff]));
                return;
            }
            console.log("ATOM_WS_RESULT:" + data.toString("hex") + ":" + isBinary);
            ws.close();
        });
        ws.on("error", (error) => console.error("ATOM_WS_ERROR:" + error.message));
    `;
    const child = spawn(atom, ["-e", source], { cwd: here, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    try {
        const code = await waitForExit(child);
        assert.equal(code, 0, stderr);
        assert.match(stdout, /ATOM_WS_RESULT:007fff:true/);
    } finally {
        await stopChild(child);
        await new Promise((resolve) => peer.close(resolve));
    }
}

await atomServerAcceptsWsPackageClient();
await atomWebSocketClientConnectsToWsPackage();
console.log("WebSocket interoperability passed: ATOM server <-> ws package, both directions.");
