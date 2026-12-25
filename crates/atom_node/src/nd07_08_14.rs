use std::io::ErrorKind;
use std::process::Command;

use atom_vm::{BuiltinHost, HostError, Value, VmContext, VmError};

fn io_error_code(err: &std::io::Error) -> &'static str {
    match err.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::NotADirectory => "ENOTDIR",
        _ => "EIO",
    }
}

fn str_arg(host: &mut dyn BuiltinHost, args: &[Value], idx: usize) -> Result<String, HostError> {
    let v = args.get(idx).copied().unwrap_or(Value::UNDEFINED);
    let s = host.to_string(v)?;
    Ok(String::from_utf16_lossy(
        &host.string_units(s).unwrap_or_default(),
    ))
}

/// Instala ND-07 (`fs`, `fs/promises`), ND-08 (`async_hooks` / `AsyncLocalStorage`) e ND-14 (`child_process`, `os`, `tty`, `readline`).
pub fn install_nd07_08_14(ctx: &mut VmContext) -> Result<(), VmError> {
    // Primitivas nativas de fs
    ctx.register_global_fn("__atom_fs_read_utf8", 1, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        match std::fs::read_to_string(&path) {
            Ok(text) => host.intern_utf8(&text),
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;
    ctx.register_global_fn("__atom_fs_write_utf8", 2, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        let data = str_arg(host, args, 1)?;
        match std::fs::write(&path, data) {
            Ok(()) => Ok(Value::UNDEFINED),
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;
    ctx.register_global_fn("__atom_fs_exists", 1, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        Ok(Value::from_bool(std::path::Path::new(&path).exists()))
    })?;
    ctx.register_global_fn("__atom_fs_mkdir", 2, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        let recursive = args.get(1).is_some_and(|v| host.to_boolean(*v));
        let res = if recursive {
            std::fs::create_dir_all(&path)
        } else {
            std::fs::create_dir(&path)
        };
        match res {
            Ok(()) => Ok(Value::UNDEFINED),
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;
    ctx.register_global_fn("__atom_fs_readdir", 1, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        match std::fs::read_dir(&path) {
            Ok(entries) => {
                let mut names = Vec::new();
                for entry in entries.flatten() {
                    names.push(entry.file_name().to_string_lossy().to_string());
                }
                names.sort();
                let json = format!(
                    "[{}]",
                    names
                        .iter()
                        .map(|n| format!("{:?}", n))
                        .collect::<Vec<_>>()
                        .join(",")
                );
                host.intern_utf8(&json)
            }
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;
    ctx.register_global_fn("__atom_fs_stat", 1, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        match std::fs::metadata(&path) {
            Ok(meta) => {
                let json = format!(
                    "{{\"size\":{},\"isFile\":{},\"isDirectory\":{}}}",
                    meta.len(),
                    meta.is_file(),
                    meta.is_dir()
                );
                host.intern_utf8(&json)
            }
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;
    ctx.register_global_fn("__atom_fs_unlink", 1, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(Value::UNDEFINED),
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;
    ctx.register_global_fn("__atom_fs_rm", 2, |host, _this, args| {
        let path = str_arg(host, args, 0)?;
        let recursive = args.get(1).is_some_and(|v| host.to_boolean(*v));
        let p = std::path::Path::new(&path);
        let res = if recursive {
            std::fs::remove_dir_all(p)
        } else if p.is_dir() {
            std::fs::remove_dir(p)
        } else {
            std::fs::remove_file(p)
        };
        match res {
            Ok(()) => Ok(Value::UNDEFINED),
            Err(e) => Err(HostError::Error(format!("{}: {e}", io_error_code(&e)))),
        }
    })?;

    // Primitivas nativas de child_process (.cmd e aspas no Windows)
    ctx.register_global_fn("__atom_cp_exec_sync", 1, |host, _this, args| {
        let cmdline = str_arg(host, args, 0)?;
        let output = if cfg!(target_os = "windows") {
            Command::new("cmd.exe").args(["/C", &cmdline]).output()
        } else {
            Command::new("sh").args(["-c", &cmdline]).output()
        };
        match output {
            Ok(out) => {
                if out.status.success() {
                    host.intern_utf8(&String::from_utf8_lossy(&out.stdout))
                } else {
                    Err(HostError::Error(format!(
                        "Command failed ({:?}): {}",
                        out.status.code(),
                        String::from_utf8_lossy(&out.stderr)
                    )))
                }
            }
            Err(e) => Err(HostError::Error(format!("spawn error: {e}"))),
        }
    })?;
    ctx.register_global_fn("__atom_cp_spawn_sync", 2, |host, _this, args| {
        let cmd = str_arg(host, args, 0)?;
        let raw_args = str_arg(host, args, 1)?;
        let arg_list: Vec<&str> = if raw_args.is_empty() {
            Vec::new()
        } else {
            raw_args.split('\0').collect()
        };
        let output =
            if cfg!(target_os = "windows") && (cmd.ends_with(".cmd") || cmd.ends_with(".bat")) {
                let mut full = vec!["/C", &cmd];
                full.extend(arg_list);
                Command::new("cmd.exe").args(full).output()
            } else {
                Command::new(&cmd).args(arg_list).output()
            };
        match output {
            Ok(out) => {
                let code = out.status.code().unwrap_or(1);
                let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                let json = format!(
                    "{{\"status\":{code},\"stdout\":{:?},\"stderr\":{:?}}}",
                    stdout, stderr
                );
                host.intern_utf8(&json)
            }
            Err(e) => Err(HostError::Error(format!("spawnSync error: {e}"))),
        }
    })?;

    let tmpdir = std::env::temp_dir().to_string_lossy().to_string();
    let homedir = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| tmpdir.clone());
    let eol = if cfg!(target_os = "windows") {
        "\\r\\n"
    } else {
        "\\n"
    };

    ctx.eval_script(&format!(
        r#"
        function __wrapFsErr(e) {{
            const msg = String((e && e.message) || e);
            const colon = msg.indexOf(":");
            const err = new Error(msg);
            if (colon > 0) err.code = msg.slice(0, colon).trim();
            return err;
        }}
        const fsPromises = {{
            readFile: async (p, opts) => {{
                try {{
                    const txt = __atom_fs_read_utf8(p);
                    return (opts === "utf8" || (opts && opts.encoding === "utf8")) ? txt : Buffer.from(txt, "utf8");
                }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            writeFile: async (p, data) => {{
                try {{ __atom_fs_write_utf8(p, Buffer.isBuffer(data) ? data.toString("utf8") : String(data)); }}
                catch (e) {{ throw __wrapFsErr(e); }}
            }},
            mkdir: async (p, opts) => {{
                try {{ __atom_fs_mkdir(p, !!(opts && opts.recursive)); }}
                catch (e) {{ throw __wrapFsErr(e); }}
            }},
            readdir: async (p) => {{
                try {{ return JSON.parse(__atom_fs_readdir(p)); }}
                catch (e) {{ throw __wrapFsErr(e); }}
            }},
            stat: async (p) => {{
                try {{
                    const s = JSON.parse(__atom_fs_stat(p));
                    return {{ size: s.size, isFile: () => s.isFile, isDirectory: () => s.isDirectory }};
                }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            unlink: async (p) => {{
                try {{ __atom_fs_unlink(p); }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            rm: async (p, opts) => {{
                try {{ __atom_fs_rm(p, !!(opts && opts.recursive)); }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
        }};
        const fsMod = {{
            promises: fsPromises,
            existsSync: (p) => __atom_fs_exists(p),
            readFileSync: (p, opts) => {{
                try {{
                    const txt = __atom_fs_read_utf8(p);
                    return (opts === "utf8" || (opts && opts.encoding === "utf8")) ? txt : Buffer.from(txt, "utf8");
                }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            writeFileSync: (p, data) => {{
                try {{ __atom_fs_write_utf8(p, Buffer.isBuffer(data) ? data.toString("utf8") : String(data)); }}
                catch (e) {{ throw __wrapFsErr(e); }}
            }},
            mkdirSync: (p, opts) => {{
                try {{ __atom_fs_mkdir(p, !!(opts && opts.recursive)); }}
                catch (e) {{ throw __wrapFsErr(e); }}
            }},
            readdirSync: (p) => {{
                try {{ return JSON.parse(__atom_fs_readdir(p)); }}
                catch (e) {{ throw __wrapFsErr(e); }}
            }},
            statSync: (p) => {{
                try {{
                    const s = JSON.parse(__atom_fs_stat(p));
                    return {{ size: s.size, isFile: () => s.isFile, isDirectory: () => s.isDirectory }};
                }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            unlinkSync: (p) => {{
                try {{ __atom_fs_unlink(p); }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            rmSync: (p, opts) => {{
                try {{ __atom_fs_rm(p, !!(opts && opts.recursive)); }} catch (e) {{ throw __wrapFsErr(e); }}
            }},
            readFile: (p, opts, cb) => {{
                if (typeof opts === "function") {{ cb = opts; opts = undefined; }}
                fsPromises.readFile(p, opts).then((v) => cb(null, v), (e) => cb(e));
            }},
            writeFile: (p, data, cb) => {{
                fsPromises.writeFile(p, data).then(() => cb && cb(null), (e) => cb && cb(e));
            }},
        }};
        globalThis.__nodeModules.fs = fsMod;
        globalThis.__nodeModules["fs/promises"] = fsPromises;

        // ND-08: AsyncLocalStorage
        class AsyncLocalStorage {{
            constructor() {{
                this._stack = [];
                this._enabled = true;
            }}
            disable() {{ this._enabled = false; this._stack = []; }}
            getStore() {{
                if (!this._enabled || this._stack.length === 0) return undefined;
                return this._stack[this._stack.length - 1];
            }}
            enterWith(store) {{ this._enabled = true; this._stack.push(store); }}
            run(store, fn, ...args) {{
                this._enabled = true;
                this._stack.push(store);
                let res;
                try {{
                    res = fn(...args);
                }} finally {{
                    this._stack.pop();
                }}
                return res;
            }}
            exit(fn, ...args) {{ return this.run(undefined, fn, ...args); }}
        }}
        globalThis.__nodeModules.async_hooks = {{ AsyncLocalStorage }};

        // ND-14: os, child_process, tty, readline
        globalThis.__nodeModules.os = {{
            platform: () => process.platform,
            arch: () => process.arch,
            homedir: () => {homedir:?},
            tmpdir: () => {tmpdir:?},
            hostname: () => process.env.COMPUTERNAME || process.env.HOSTNAME || "localhost",
            EOL: "{eol}",
            cpus: () => [{{ model: "ATOM Virtual CPU", speed: 3000 }}],
        }};
        globalThis.__nodeModules.child_process = {{
            execSync: (cmd) => Buffer.from(__atom_cp_exec_sync(String(cmd)), "utf8"),
            spawnSync: (cmd, args) => {{
                const joined = Array.isArray(args) ? args.map(String).join("\0") : "";
                const res = JSON.parse(__atom_cp_spawn_sync(String(cmd), joined));
                return {{
                    status: res.status,
                    stdout: Buffer.from(res.stdout, "utf8"),
                    stderr: Buffer.from(res.stderr, "utf8"),
                }};
            }},
        }};
        globalThis.__nodeModules.tty = {{
            isatty: () => false,
        }};
        const EventEmitter = globalThis.__nodeModules.events;
        globalThis.__nodeModules.readline = {{
            createInterface: (opts) => {{
                const rl = new EventEmitter();
                rl.close = () => rl.emit("close");
                rl.question = (q, cb) => cb("");
                return rl;
            }},
        }};
        "#
    ))?;
    Ok(())
}
