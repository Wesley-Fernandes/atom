import { spawn } from "node:child_process";
import { request } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const atom = path.resolve(here, "../../target/debug/atom.exe");

const child = spawn(atom, [path.join(here, "_probe-express.cjs")], { cwd: here, stdio: ["ignore", "pipe", "pipe"] });
let out = "", err = "";
child.stdout.setEncoding("utf8").on("data", c => out += c);
child.stderr.setEncoding("utf8").on("data", c => err += c);

const ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timeout ready\n" + out + err)), 15000);
    child.stdout.on("data", () => {
        const m = out.match(/PROBE_READY:(\d+)/);
        if (m) { clearTimeout(timer); resolve(Number(m[1])); }
    });
    child.on("exit", c => { clearTimeout(timer); reject(new Error("exit " + c + "\n" + out + err)); });
});

function req(port, method, urlPath, body, headers = {}) {
    return new Promise((resolve, reject) => {
        const r = request({ host: "127.0.0.1", port, method, path: urlPath, headers: { ...headers, ...(body ? { "content-length": Buffer.byteLength(body) } : {}) } }, res => {
            let data = "";
            res.setEncoding("utf8");
            res.on("data", c => data += c);
            res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, body: data }));
        });
        r.on("error", reject);
        r.setTimeout(5000, () => r.destroy(new Error("request timeout")));
        if (body) r.write(body);
        r.end();
    });
}

try {
    const port = await ready;
    const tests = [
        ["ping", () => req(port, "GET", "/ping")],
        ["json", () => req(port, "POST", "/json", JSON.stringify({ a: 1 }), { "content-type": "application/json" })],
        ["form", () => req(port, "POST", "/form", "x=1&y=dois", { "content-type": "application/x-www-form-urlencoded" })],
        ["raw", () => req(port, "POST", "/raw", "abc", { "content-type": "application/octet-stream" })],
        ["static", () => req(port, "GET", "/static/hello.txt")],
        ["cookie", () => req(port, "GET", "/cookie", null, { cookie: "existing=1" })],
        ["router", () => req(port, "GET", "/router/item")],
        ["boom", () => req(port, "GET", "/boom")],
    ];
    for (const [name, fn] of tests) {
        try {
            const r = await fn();
            console.log(name, r.status, r.headers["x-probe-mw"] ?? "-", (r.headers["set-cookie"] ?? []).join("|"), r.body.slice(0, 200));
        } catch (e) {
            console.log(name, "ERROR", e.message);
        }
    }
} catch (e) {
    console.error("SERVER ERROR", e.message);
} finally {
    child.kill();
}
