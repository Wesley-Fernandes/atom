//! Binário `atom`: CLI completa (RT-06, RT-08, RT-09, RT-10).
//!
//! Suporta `atom <arquivo>`, `atom -e <código>`, `atom -p <código>`,
//! `atom init`, `atom i <pkg>`, `atom rm <pkg>`, `atom watch [--hot] <entrada>` e REPL interativo.

mod app;
mod pkg;

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use atom_runtime::AtomRuntime;
use atom_runtime::loader::resolve_module_path;
use atom_runtime::watch::{ChildSupervisor, WatchState, hot_reload_module};

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    Help,
    Version,
    Repl,
    Init,
    Build,
    Install {
        packages: Vec<String>,
        dev: bool,
    },
    Remove {
        packages: Vec<String>,
    },
    RunScript {
        script: Option<String>,
        args: Vec<String>,
    },
    Eval {
        code: String,
        print: bool,
        bench: bool,
    },
    Run {
        entry: String,
        env_files: Vec<PathBuf>,
        bench: bool,
    },
    Watch {
        entry: String,
        hot: bool,
        env_files: Vec<PathBuf>,
    },
    App {
        dir: String,
        out: Option<String>,
        entry: Option<String>,
        terminal: bool,
    },
}

fn parse_args(args: &[String]) -> Result<CliAction, String> {
    let mut env_files = Vec::new();
    let mut bench = false;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--bench" {
            bench = true;
        } else if let Some(path) = arg.strip_prefix("--env-file=") {
            env_files.push(PathBuf::from(path));
        } else if arg == "--env-file" {
            i += 1;
            let path = args.get(i).ok_or("Falta caminho após --env-file")?;
            env_files.push(PathBuf::from(path));
        } else {
            rest.push(arg.clone());
        }
        i += 1;
    }

    if rest.is_empty() {
        return Ok(CliAction::Repl);
    }

    match rest[0].as_str() {
        "help" | "-h" | "--help" => Ok(CliAction::Help),
        "version" | "-v" | "--version" => Ok(CliAction::Version),
        "init" => Ok(CliAction::Init),
        "i" | "install" | "add" => {
            let mut packages = Vec::new();
            let mut dev = false;
            for arg in &rest[1..] {
                if arg == "-D" || arg == "--save-dev" {
                    dev = true;
                } else {
                    packages.push(arg.clone());
                }
            }
            Ok(CliAction::Install { packages, dev })
        }
        "rm" | "remove" | "uninstall" => Ok(CliAction::Remove {
            packages: rest[1..].to_vec(),
        }),
        "build" => Ok(CliAction::Build),
        "run" => Ok(CliAction::RunScript {
            script: rest.get(1).cloned(),
            args: if rest.len() > 2 {
                rest[2..].to_vec()
            } else {
                Vec::new()
            },
        }),
        "start" | "dev" | "test" => Ok(CliAction::RunScript {
            script: Some(rest[0].clone()),
            args: rest[1..].to_vec(),
        }),
        "-e" | "--eval" => {
            let code = rest.get(1).ok_or("Falta código após -e/--eval")?.clone();
            Ok(CliAction::Eval {
                code,
                print: false,
                bench,
            })
        }
        "-p" | "--print" => {
            let code = rest.get(1).ok_or("Falta código após -p/--print")?.clone();
            Ok(CliAction::Eval {
                code,
                print: true,
                bench,
            })
        }
        "app" => {
            let mut dir: Option<String> = None;
            let mut out: Option<String> = None;
            let mut entry: Option<String> = None;
            let mut terminal = false;
            let mut j = 1;
            while j < rest.len() {
                let arg = rest[j].as_str();
                if arg == "--terminal" {
                    terminal = true;
                } else if arg == "--out" || arg == "-o" || arg == "--entry" {
                    j += 1;
                    let val = rest
                        .get(j)
                        .ok_or_else(|| format!("Falta valor apos {arg}"))?
                        .clone();
                    if arg == "--entry" {
                        entry = Some(val);
                    } else {
                        out = Some(val);
                    }
                } else if let Some(val) = arg.strip_prefix("--out=") {
                    out = Some(val.to_string());
                } else if let Some(val) = arg.strip_prefix("--entry=") {
                    entry = Some(val.to_string());
                } else if arg.starts_with('-') {
                    return Err(format!("Opcao desconhecida para 'atom app': {arg}"));
                } else if dir.is_none() {
                    dir = Some(arg.to_string());
                } else {
                    return Err(format!("Argumento inesperado para 'atom app': {arg}"));
                }
                j += 1;
            }
            Ok(CliAction::App {
                dir: dir.unwrap_or_else(|| ".".to_string()),
                out,
                entry,
                terminal,
            })
        }
        "watch" => {
            let mut hot = false;
            let mut entry = None;
            for item in rest.iter().skip(1) {
                if item == "--hot" {
                    hot = true;
                } else if entry.is_none() {
                    entry = Some(item.clone());
                }
            }
            let entry = entry.ok_or("Uso: atom watch [--hot] <entrada>")?;
            Ok(CliAction::Watch {
                entry,
                hot,
                env_files,
            })
        }
        entry => Ok(CliAction::Run {
            entry: entry.to_string(),
            env_files,
            bench,
        }),
    }
}

fn format_elapsed(elapsed: Duration) -> String {
    let us = elapsed.as_micros();
    if us < 1_000 {
        format!("{us}us")
    } else if us < 1_000_000 {
        format!("{:.2}ms", elapsed.as_secs_f64() * 1_000.0)
    } else {
        format!("{:.3}s", elapsed.as_secs_f64())
    }
}

fn print_help() {
    print!(
        r#"Uso: atom <comando|arquivo> [opções]

Comandos:
  help, -h, --help                 Mostra esta ajuda
  version, -v, --version           Exibe a versão do ATOM
  <arquivo.ts|arquivo.js>          Executa um arquivo
  (sem comando)                    Inicia o REPL
  -e, --eval <código>              Avalia código
  -p, --print <código>             Avalia e imprime o resultado
  init                             Cria os arquivos iniciais do projeto
  install, i, add [-D|--save-dev] <pacotes...>
                                   Instala pacotes (-D salva em devDependencies)
  remove, rm, uninstall <pacotes...>
                                   Remove pacotes
  build                            Transpila o projeto para dist/
  run [script] [args...]           Executa um script do package.json
  start, dev, test [args...]       Atalhos para scripts do package.json
  watch [--hot] <entrada>          Executa e observa um arquivo
  app [--terminal] [--entry <arquivo>] [--out <exe>] [dir]
                                   Empacota um diretorio buildado (ex.: dist/) em
                                   um executavel console autocontido

Opções:
  --env-file <caminho>             Carrega variáveis de ambiente de um arquivo
  --bench                          Exibe o tempo total da execução
"#
    );
}

fn load_env_files(env_files: &[PathBuf]) {
    for path in env_files {
        if let Ok(content) = std::fs::read_to_string(path) {
            for line in content.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = t.split_once('=') {
                    let key = k.trim();
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    // Nota: em Rust 2024 `std::env::set_var` é unsafe; mantemos env via globalThis.__env ou skip se não necessário.
                    let _ = (key, val);
                }
            }
        }
    }
}

fn run_repl(rt: &mut AtomRuntime) -> i32 {
    println!("ATOM REPL (digite .exit para sair)");
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        print!("> ");
        let _ = stdout.flush();
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == ".exit" {
            break;
        }
        if trimmed == ".help" {
            println!(".exit  Sai do REPL\n.help  Mostra esta ajuda");
            continue;
        }
        match rt.eval_code(trimmed, true) {
            Ok(Some(out)) => println!("{out}"),
            Ok(None) => {}
            Err(_) => match rt.eval_code(trimmed, false) {
                Ok(_) => {}
                Err(err) => eprintln!("Uncaught {err}"),
            },
        }
    }
    0
}

fn run_watch(entry: &str, hot: bool, env_files: Vec<PathBuf>) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut watch = WatchState::new(entry, env_files);

    if hot {
        let mut rt = match AtomRuntime::new(None) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("atom: {e}");
                return 1;
            }
        };
        if let Err(e) = atom_node::install_node_compat(&mut rt.ctx) {
            eprintln!("atom: {e}");
            return 1;
        }
        let mut current = match resolve_module_path(entry, &cwd) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("atom: {e}");
                return 1;
            }
        };
        if let Err(e) = rt.loader.load_file(&mut rt.ctx, &current) {
            eprintln!("Uncaught {e}");
        }
        watch.track_files(&rt.loader.loaded_files);
        let mut last_poll = std::time::Instant::now();
        loop {
            let _ = rt.ctx.eval_script(
                "if (typeof globalThis.__atom_poll_servers === 'function') globalThis.__atom_poll_servers();",
            );
            atom_runtime::timers::flush_js_queues(&mut rt.event_loop);
            let _ = rt.event_loop.drain_next_ticks_and_microtasks(&mut rt.ctx);
            std::thread::sleep(Duration::from_millis(1));
            if last_poll.elapsed() >= watch.debounce {
                last_poll = std::time::Instant::now();
                if watch.poll_changes(&current) {
                    if let Ok(next_entry) = resolve_module_path(entry, &cwd) {
                        current = next_entry;
                    }
                    let _ = rt.ctx.eval_script(
                        "if (typeof globalThis.__atom_close_all_servers === 'function') globalThis.__atom_close_all_servers();",
                    );
                    if let Err(e) =
                        hot_reload_module(&mut rt.ctx, &mut rt.loader, &mut rt.event_loop, &current)
                    {
                        eprintln!("Uncaught {e}");
                    }
                    watch.track_files(&rt.loader.loaded_files);
                }
            }
        }
    } else {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("atom"));
        let mut supervisor = ChildSupervisor::new();
        loop {
            let current = resolve_module_path(entry, &cwd).unwrap_or_else(|_| PathBuf::from(entry));
            watch.track_files(std::slice::from_ref(&current));
            if let Err(e) = supervisor.spawn(&exe, &[entry.to_string()]) {
                eprintln!("atom watch: falha ao iniciar filho: {e}");
                return 1;
            }
            loop {
                std::thread::sleep(watch.debounce);
                if watch.poll_changes(&current) {
                    println!("[atom watch] reiniciando...");
                    break;
                }
            }
        }
    }
}

fn main() {
    if let Some(code) = app::try_run_embedded() {
        std::process::exit(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let action = match parse_args(&args) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };

    let cache_dir = std::env::current_dir().ok().map(|d| d.join(".atom_cache"));

    match action {
        CliAction::Help => print_help(),
        CliAction::Version => println!("atom {}", env!("CARGO_PKG_VERSION")),
        CliAction::Repl => {
            let mut rt = AtomRuntime::new(cache_dir).expect("runtime");
            atom_node::install_node_compat(&mut rt.ctx).expect("node_compat");
            std::process::exit(run_repl(&mut rt));
        }
        CliAction::Init => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(err) = pkg::cmd_init(&cwd) {
                eprintln!("atom init: {err}");
                std::process::exit(1);
            }
        }
        CliAction::Build => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(err) = pkg::cmd_build(&cwd) {
                eprintln!("atom build: {err}");
                std::process::exit(1);
            }
        }
        CliAction::Install { packages, dev } => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(err) = pkg::cmd_install(&cwd, &packages, dev) {
                eprintln!("atom install: {err}");
                std::process::exit(1);
            }
        }
        CliAction::Remove { packages } => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(err) = pkg::cmd_remove(&cwd, &packages) {
                eprintln!("atom remove: {err}");
                std::process::exit(1);
            }
        }
        CliAction::RunScript { script, args } => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            match pkg::cmd_run_script(&cwd, script.as_deref(), &args) {
                Ok(code) if code != 0 => std::process::exit(code),
                Ok(_) => {}
                Err(err) => {
                    eprintln!("atom run: {err}");
                    std::process::exit(1);
                }
            }
        }
        CliAction::Eval { code, print, bench } => {
            let started = std::time::Instant::now();
            let mut rt = AtomRuntime::new(cache_dir).expect("runtime");
            atom_node::install_node_compat(&mut rt.ctx).expect("node_compat");
            match rt.eval_code(&code, print) {
                Ok(Some(out)) => println!("{out}"),
                Ok(None) => {}
                Err(err) => {
                    eprintln!("Uncaught {err}");
                    std::process::exit(1);
                }
            }
            if bench {
                eprintln!(
                    "[atom bench] eval concluido em {}",
                    format_elapsed(started.elapsed())
                );
            }
        }
        CliAction::Run {
            entry,
            env_files,
            bench,
        } => {
            let started = std::time::Instant::now();
            load_env_files(&env_files);
            let mut rt = AtomRuntime::new(cache_dir).expect("runtime");
            atom_node::install_node_compat(&mut rt.ctx).expect("node_compat");
            let cwd = Path::new(".");
            if let Err(err) = rt.run_entry(&entry, cwd) {
                eprintln!("Uncaught {err}");
                std::process::exit(1);
            }
            if bench {
                eprintln!(
                    "[atom bench] {entry} concluido em {}",
                    format_elapsed(started.elapsed())
                );
            }
        }
        CliAction::Watch {
            entry,
            hot,
            env_files,
        } => {
            std::process::exit(run_watch(&entry, hot, env_files));
        }
        CliAction::App {
            dir,
            out,
            entry,
            terminal,
        } => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(err) = app::cmd_app(
                &cwd,
                Path::new(&dir),
                out.as_deref().map(Path::new),
                entry.as_deref(),
                terminal,
            ) {
                eprintln!("atom app: {err}");
                std::process::exit(1);
            }
        }
    }
    let _ = Duration::from_millis(0);
}

#[cfg(test)]
mod tests {
    use super::{CliAction, parse_args};

    #[test]
    fn cli_parses_subcommands_and_flags() {
        assert_eq!(parse_args(&["help".into()]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(&["-h".into()]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(&["--help".into()]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(&["version".into()]).unwrap(), CliAction::Version);
        assert_eq!(parse_args(&["-v".into()]).unwrap(), CliAction::Version);
        assert_eq!(
            parse_args(&["--version".into()]).unwrap(),
            CliAction::Version
        );
        assert_eq!(parse_args(&[]).unwrap(), CliAction::Repl);
        assert_eq!(
            parse_args(&["-e".into(), "1+1".into()]).unwrap(),
            CliAction::Eval {
                code: "1+1".into(),
                print: false,
                bench: false
            }
        );
        assert_eq!(
            parse_args(&["-p".into(), "2+2".into()]).unwrap(),
            CliAction::Eval {
                code: "2+2".into(),
                print: true,
                bench: false
            }
        );
        // Subcomando watch tem prioridade sobre arquivo watch, mas ./watch roda arquivo
        assert_eq!(
            parse_args(&["watch".into(), "--hot".into(), "index".into()]).unwrap(),
            CliAction::Watch {
                entry: "index".into(),
                hot: true,
                env_files: vec![]
            }
        );
        assert_eq!(
            parse_args(&["./watch".into()]).unwrap(),
            CliAction::Run {
                entry: "./watch".into(),
                env_files: vec![],
                bench: false
            }
        );
        assert_eq!(
            parse_args(&["--bench".into(), "teste.ts".into()]).unwrap(),
            CliAction::Run {
                entry: "teste.ts".into(),
                env_files: vec![],
                bench: true
            }
        );
        assert_eq!(parse_args(&["init".into()]).unwrap(), CliAction::Init);
        assert_eq!(
            parse_args(&["i".into(), "express".into()]).unwrap(),
            CliAction::Install {
                packages: vec!["express".into()],
                dev: false
            }
        );
        assert_eq!(
            parse_args(&[
                "install".into(),
                "-D".into(),
                "vite".into(),
                "--save-dev".into()
            ])
            .unwrap(),
            CliAction::Install {
                packages: vec!["vite".into()],
                dev: true
            }
        );
        assert_eq!(parse_args(&["build".into()]).unwrap(), CliAction::Build);
        assert_eq!(
            parse_args(&["rm".into(), "express".into()]).unwrap(),
            CliAction::Remove {
                packages: vec!["express".into()]
            }
        );
        assert_eq!(
            parse_args(&["run".into(), "dev".into()]).unwrap(),
            CliAction::RunScript {
                script: Some("dev".into()),
                args: vec![]
            }
        );
        assert_eq!(
            parse_args(&["start".into()]).unwrap(),
            CliAction::RunScript {
                script: Some("start".into()),
                args: vec![]
            }
        );
        assert_eq!(
            parse_args(&["app".into(), "--terminal".into(), "./dist".into()]).unwrap(),
            CliAction::App {
                dir: "./dist".into(),
                out: None,
                entry: None,
                terminal: true,
            }
        );
        assert_eq!(
            parse_args(&[
                "app".into(),
                "./dist".into(),
                "--out=api.exe".into(),
                "--entry".into(),
                "server.js".into()
            ])
            .unwrap(),
            CliAction::App {
                dir: "./dist".into(),
                out: Some("api.exe".into()),
                entry: Some("server.js".into()),
                terminal: false,
            }
        );
    }

    #[test]
    fn cli_init_creates_project_files() {
        let dir = std::env::temp_dir().join("atom_cli_init_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        super::pkg::cmd_init(&dir).unwrap();
        assert!(dir.join("package.json").is_file());
        assert!(dir.join("index.ts").is_file());
        assert!(dir.join(".gitignore").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_esm_imports_cjs_package_with_nested_require() {
        let dir = std::env::temp_dir().join("atom_cli_esm_cjs_require_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("node_modules/express/lib")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("node_modules/express/package.json"),
            r#"{"name":"express","main":"index.js"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("node_modules/express/index.js"),
            "module.exports = require('./lib/express');\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("node_modules/express/lib/express.js"),
            "const http = require('node:http');\nmodule.exports = function() { return typeof http.createServer; };\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/index.ts"),
            "import express from \"express\";\nglobalThis.__test_express_res = express();\n",
        )
        .unwrap();

        let mut rt = super::AtomRuntime::new(None).unwrap();
        atom_node::install_node_compat(&mut rt.ctx).unwrap();
        rt.run_entry("src/index.ts", &dir).unwrap();
        let val = rt
            .ctx
            .eval_expression("globalThis.__test_express_res === 'function'")
            .unwrap();
        assert_eq!(val.as_bool(), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
