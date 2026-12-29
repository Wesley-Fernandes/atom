import { spawn } from "node:child_process";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const ATOM = process.env.ATOM_BIN ?? path.join(ROOT, "target", "release", "atom.exe");
const DURATION_MS = Number(process.env.BENCH_DURATION_MS ?? 3000);
const REPEATS = Number(process.env.BENCH_REPEATS ?? 3);
const CONCURRENCY = [1, 10];
const LATENCY_SAMPLE_RATE = 64;

const SERVERS = [
    {
        name: "tcp",
        file: "atom-tcp-server.cjs",
        ready: /ATOM_TCP_READY:(\d+)/,
        request: measureTcp,
    },
    {
        name: "http",
        file: "atom-http-server.cjs",
        ready: /ATOM_HTTP_READY:(\d+)/,
        request: measureHttp,
    },
    {
        name: "express",
        file: "atom-express-server.cjs",
        ready: /ATOM_EXPRESS_READY:(\d+)/,
        request: measureHttp,
        path: "/ping",
    },
];

function median(values) {
    return [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];
}

function percentile(values, fraction) {
    const sorted = [...values].sort((a, b) => a - b);
    return sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * fraction))];
}

async function startServer(runtime, config) {
    const command = runtime === "atom" ? ATOM : process.execPath;
    const child = spawn(command, [path.join(ROOT, "tests", "compat", config.file)], {
        cwd: ROOT,
        stdio: ["ignore", "pipe", "pipe"],
        env: { ...process.env, ATOM_NO_JIT: "0" },
    });
    let stdout = "";
    let stderr = "";
    let port = 0;
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
        stdout += chunk;
        const match = stdout.match(config.ready);
        if (match) port = Number(match[1]);
    });
    child.stderr.on("data", (chunk) => {
        stderr += chunk;
    });

    const deadline = Date.now() + 20000;
    while (!port && child.exitCode === null && Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 20));
    }
    if (!port) {
        child.kill();
        throw new Error(`${runtime}/${config.name} failed to start: ${stdout}\n${stderr}`);
    }
    return { child, port };
}

function connectTcp(port) {
    return new Promise((resolve, reject) => {
        const socket = net.createConnection({ host: "127.0.0.1", port });
        let buffered = Buffer.alloc(0);
        let waiter = null;

        socket.on("connect", () => {
            resolve({
                socket,
                ping() {
                    return new Promise((done, fail) => {
                        waiter = { done, fail };
                        socket.write("PING", (error) => {
                            if (error && waiter) {
                                const current = waiter;
                                waiter = null;
                                current.fail(error);
                            }
                        });
                        deliver();
                    });
                },
            });
        });
        socket.on("data", (data) => {
            buffered = Buffer.concat([buffered, data]);
            deliver();
        });
        socket.on("error", (error) => {
            if (waiter) {
                const current = waiter;
                waiter = null;
                current.fail(error);
            }
            reject(error);
        });

        function deliver() {
            if (!waiter || buffered.length < 2) return;
            const current = waiter;
            waiter = null;
            const response = buffered.subarray(0, 2).toString();
            buffered = buffered.subarray(2);
            if (response === "OK") current.done();
            else current.fail(new Error(`unexpected TCP response: ${response}`));
        }
    });
}

function requestHttp(port, agent, requestPath) {
    return new Promise((resolve, reject) => {
        const request = http.get(
            {
                host: "127.0.0.1",
                port,
                path: requestPath,
                agent,
            },
            (response) => {
                response.resume();
                response.on("end", () => {
                    if (response.statusCode === 200) resolve();
                    else reject(new Error(`unexpected HTTP status: ${response.statusCode}`));
                });
            },
        );
        request.on("error", reject);
    });
}

async function measureTcp(port, concurrency) {
    const clients = await Promise.all(
        Array.from({ length: concurrency }, () => connectTcp(port)),
    );
    try {
        await Promise.all(clients.map((client) => client.ping()));
        return await measureWorkers(clients, (client) => client.ping());
    } finally {
        for (const client of clients) client.socket.destroy();
    }
}

async function measureHttp(port, concurrency, requestPath) {
    const agent = new http.Agent({
        keepAlive: true,
        maxSockets: concurrency,
        maxFreeSockets: concurrency,
    });
    const clients = Array.from({ length: concurrency }, (_, index) => index);
    try {
        await Promise.all(
            clients.map(() => requestHttp(port, agent, requestPath)),
        );
        return await measureWorkers(clients, () => requestHttp(port, agent, requestPath));
    } finally {
        agent.destroy();
    }
}

async function measureWorkers(clients, send) {
    const latencies = [];
    let requests = 0;
    let active = true;
    const start = performance.now();
    const workers = clients.map(async (client) => {
        let sequence = 0;
        while (active) {
            const sampleLatency = sequence % LATENCY_SAMPLE_RATE === 0;
            const requestStart = sampleLatency ? performance.now() : 0;
            await send(client);
            requests++;
            sequence++;
            if (sampleLatency) latencies.push(performance.now() - requestStart);
        }
    });

    await new Promise((resolve) => setTimeout(resolve, DURATION_MS));
    active = false;
    await Promise.all(workers);
    const elapsed = performance.now() - start;
    return {
        requestsPerSecond: Math.round((requests * 1000) / elapsed),
        latencyP50Ms: Number(percentile(latencies, 0.5).toFixed(3)),
        latencyP95Ms: Number(percentile(latencies, 0.95).toFixed(3)),
    };
}

async function run() {
    for (const runtime of ["node", "atom"]) {
        for (const config of SERVERS) {
            const { child, port } = await startServer(runtime, config);
            try {
                for (const concurrency of CONCURRENCY) {
                    const samples = [];
                    for (let index = 0; index < REPEATS; index++) {
                        samples.push(
                            await config.request(port, concurrency, config.path ?? "/"),
                        );
                    }
                    console.log(
                        JSON.stringify({
                            runtime,
                            server: config.name,
                            concurrency,
                            samples,
                            medianReqPerSec: median(
                                samples.map((sample) => sample.requestsPerSecond),
                            ),
                            medianLatencyP50Ms: median(
                                samples.map((sample) => sample.latencyP50Ms),
                            ),
                            medianLatencyP95Ms: median(
                                samples.map((sample) => sample.latencyP95Ms),
                            ),
                        }),
                    );
                }
            } finally {
                if (child.exitCode === null) child.kill();
            }
        }
    }
}

run().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
