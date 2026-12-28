import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { io } from "socket.io-client";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const atom = process.env.ATOM_BIN || path.join(root, "target", "debug", "atom.exe");

function waitForReady(child, timeoutMs = 10000) {
    return new Promise((resolve, reject) => {
        let pending = "";
        const timer = setTimeout(() => {
            cleanup();
            reject(new Error("Timed out waiting for Atom Socket.IO server"));
        }, timeoutMs);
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
                if (line.startsWith("ATOM_SOCKETIO_READY:")) {
                    cleanup();
                    resolve(Number(line.slice("ATOM_SOCKETIO_READY:".length)));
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
            reject(new Error("Atom exited before Socket.IO readiness: " + code));
        };
        child.stdout.on("data", onData);
        child.on("error", onError);
        child.on("exit", onExit);
    });
}

const child = spawn(atom, [path.join(here, "atom-socketio-server.cjs")], {
    cwd: here,
    stdio: ["ignore", "pipe", "pipe"],
});
let stdout = "";
let stderr = "";
child.stdout.setEncoding("utf8");
child.stderr.setEncoding("utf8");
child.stdout.on("data", (chunk) => { stdout += chunk; });
child.stderr.on("data", (chunk) => { stderr += chunk; });

let client;
try {
    const port = await waitForReady(child);
    const transports = process.env.SOCKETIO_TRANSPORT
        ? [process.env.SOCKETIO_TRANSPORT]
        : ["polling", "websocket"];
    for (const transport of transports) {
        client = io("http://127.0.0.1:" + port, {
            transports: [transport],
            reconnection: false,
            timeout: 5000,
        });
        const value = await new Promise((resolve, reject) => {
            const timer = setTimeout(() => reject(new Error("Socket.IO echo timed out")), 7000);
            client.once("connect", () => client.emit("echo", { message: "hello", number: 42 }));
            client.once("echo", (data) => {
                clearTimeout(timer);
                resolve(data);
            });
            client.once("connect_error", (error) => {
                clearTimeout(timer);
                console.error("Socket.IO client error:", error.message, error.description, error.context);
                reject(error);
            });
        });
        assert.deepEqual(value, { message: "hello", number: 42 });
        client.close();
        client = undefined;
        console.log("Socket.IO " + transport + " echo passed.");
    }
} catch (error) {
    throw new Error(error.message + "\nATOM stdout:\n" + stdout + "\nATOM stderr:\n" + stderr);
} finally {
    if (client) client.close();
    if (child.exitCode === null) {
        child.kill();
        await new Promise((resolve) => child.once("exit", resolve));
    }
}
