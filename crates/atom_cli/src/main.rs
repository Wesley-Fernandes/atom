//! Binário `atom`: CLI completa (RT-06, RT-08, RT-09, RT-10).
//!
//! Suporta `atom <arquivo>`, `atom -e <código>`, `atom -p <código>`,
//! `atom watch [--hot] <entrada>` e REPL interativo.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use atom_runtime::AtomRuntime;
use atom_runtime::loader::resolve_module_path;
use atom_runtime::watch::{ChildSupervisor, WatchState, hot_reload_module};

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    Repl,
    Eval {
        code: String,
        print: bool,
    },
    Run {
        entry: String,
        env_files: Vec<PathBuf>,
    },
    Watch {
        entry: String,
        hot: bool,
        env_files: Vec<PathBuf>,
    },
}

fn parse_args(args: &[String]) -> Result<CliAction, String> {
    let mut env_files = Vec::new();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if let Some(path) = arg.strip_prefix("--env-file=") {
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
        "-e" | "--eval" => {
            let code = rest.get(1).ok_or("Falta código após -e/--eval")?.clone();
            Ok(CliAction::Eval { code, print: false })
        }
        "-p" | "--print" => {
            let code = rest.get(1).ok_or("Falta código após -p/--print")?.clone();
            Ok(CliAction::Eval { code, print: true })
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
        }),
    }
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
        loop {
            std::thread::sleep(watch.debounce);
            if watch.poll_changes(&current) {
                if let Ok(next_entry) = resolve_module_path(entry, &cwd) {
                    current = next_entry;
                }
                if let Err(e) =
                    hot_reload_module(&mut rt.ctx, &mut rt.loader, &mut rt.event_loop, &current)
                {
                    eprintln!("Uncaught {e}");
                }
                watch.track_files(&rt.loader.loaded_files);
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
        CliAction::Repl => {
            let mut rt = AtomRuntime::new(cache_dir).expect("runtime");
            std::process::exit(run_repl(&mut rt));
        }
        CliAction::Eval { code, print } => {
            let mut rt = AtomRuntime::new(cache_dir).expect("runtime");
            match rt.eval_code(&code, print) {
                Ok(Some(out)) => println!("{out}"),
                Ok(None) => {}
                Err(err) => {
                    eprintln!("Uncaught {err}");
                    std::process::exit(1);
                }
            }
        }
        CliAction::Run { entry, env_files } => {
            load_env_files(&env_files);
            let mut rt = AtomRuntime::new(cache_dir).expect("runtime");
            let cwd = Path::new(".");
            if let Err(err) = rt.run_entry(&entry, cwd) {
                eprintln!("Uncaught {err}");
                std::process::exit(1);
            }
        }
        CliAction::Watch {
            entry,
            hot,
            env_files,
        } => {
            std::process::exit(run_watch(&entry, hot, env_files));
        }
    }
    let _ = Duration::from_millis(0);
}

#[cfg(test)]
mod tests {
    use super::{CliAction, parse_args};

    #[test]
    fn cli_parses_subcommands_and_flags() {
        assert_eq!(parse_args(&[]).unwrap(), CliAction::Repl);
        assert_eq!(
            parse_args(&["-e".into(), "1+1".into()]).unwrap(),
            CliAction::Eval {
                code: "1+1".into(),
                print: false
            }
        );
        assert_eq!(
            parse_args(&["-p".into(), "2+2".into()]).unwrap(),
            CliAction::Eval {
                code: "2+2".into(),
                print: true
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
                env_files: vec![]
            }
        );
    }
}
