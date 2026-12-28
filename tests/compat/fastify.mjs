import assert from "node:assert/strict";
import { get } from "node:http";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const atom = process.env.ATOM_BIN || path.join(root, "target", "debug", "atom.exe");

function waitForReady(child, timeoutMs = 10000) {
    return new Promise((resolve, reject) => {
        let pending = "";
        const timer = setTimeout(() => {
            cleanup();
            reject(new Error("Timed out waiting for Atom Fastify server"));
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
                if (line.startsWith("ATOM_FASTIFY_READY:")) {
                    cleanup();
                    resolve(Number(line.slice("ATOM_FASTIFY_READY:".length)));
                    return;
                }
                if (line.startsWith("ATOM_FASTIFY_ERROR:")) {
                    cleanup();
                    reject(new Error(line));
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
            reject(new Error("Atom exited before Fastify readiness: " + code));
        };
        child.stdout.on("data", onData);
        child.on("error", onError);
        child.on("exit", onExit);
    });
}

function stopChild(child) {
    if (child.exitCode !== null) return Promise.resolve();
    child.kill();
    return new Promise((resolve) => child.once("exit", resolve));
}

const child = spawn(atom, [path.join(here, "atom-fastify-server.cjs")], {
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
    const port = await waitForReady(child);
    const response = await new Promise((resolve, reject) => {
        const request = get("http://127.0.0.1:" + port + "/ping", (res) => {
            let body = "";
            res.setEncoding("utf8");
            res.on("data", (chunk) => { body += chunk; });
            res.on("end", () => resolve({ statusCode: res.statusCode, body }));
        });
        request.on("error", reject);
        request.setTimeout(5000, () => request.destroy(new Error("Fastify GET timed out")));
    });
    assert.equal(response.statusCode, 200, "Unexpected response body: " + response.body);
    assert.deepEqual(JSON.parse(response.body), { pong: true, server: "fastify" });
    console.log("Fastify GET /ping passed.");
} catch (error) {
    throw new Error(error.message + "\nATOM stdout:\n" + stdout + "\nATOM stderr:\n" + stderr);
} finally {
    await stopChild(child);
}
