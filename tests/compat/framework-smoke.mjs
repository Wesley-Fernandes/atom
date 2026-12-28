import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const atom = process.env.ATOM_BIN || path.join(root, "target", "debug", "atom.exe");
const packages = ["express", "fastify", "koa", "socket.io", "socket.io-client"];
let incompatible = 0;

for (const name of packages) {
    const result = spawnSync(atom, ["-e", `require(${JSON.stringify(name)});`], {
        cwd: here,
        encoding: "utf8",
    });
    const output = (result.stdout || "") + (result.stderr || "");
    const error = result.error && result.error.message;
    if (result.status !== 0 || /\bUncaught\b/.test(output) || error) {
        incompatible++;
        console.error(`INCOMPATIBLE ${name}:\n${error || output.trim()}`);
    } else {
        console.log(`LOADS ${name}`);
    }
}

if (incompatible > 0) {
    console.error(`${incompatible}/${packages.length} framework packages failed to load.`);
    process.exitCode = 1;
} else {
    console.log("All pinned framework packages loaded.");
}
