//! Automação do projeto ATOM (`cargo xtask ...`), sem bash nem make.

mod bench;
mod process;
mod t262;
mod workspace;

#[cfg(test)]
mod tests;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = run(&args);
    if code != 0 {
        std::process::exit(code);
    }
}

fn run(args: &[String]) -> i32 {
    let root = workspace::find_root();
    let Some(command) = args.first().map(String::as_str) else {
        print_usage();
        return 2;
    };
    match command {
        "check" => cmd_check(&root),
        "lint" => cmd_lint(&root),
        "test" => cmd_test(&root, &args[1..]),
        "t262" => cmd_t262(&root, &args[1..]),
        "bench" => bench::run_cli(&root, &args[1..]),
        "project" => cmd_project(&root, &args[1..]),
        "-h" | "--help" | "help" => {
            print_usage();
            0
        }
        other => {
            eprintln!("comando desconhecido: {other}");
            print_usage();
            2
        }
    }
}

fn print_usage() {
    println!(
        "\
uso: cargo xtask <comando> [args]
  check
  lint
  test <crate> [nome]
  test --changed
  test --all
  t262 <filtro> [--engine node] [--update-allowlist]
  bench <nome|all> [--update-baseline]
  project sync [--dry-run]"
    );
}

fn step(root: &std::path::Path, label: &str, program: &str, args: &[&str]) -> bool {
    let owned: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
    process::run_step(root, label, program, &owned)
}

fn cmd_check(root: &std::path::Path) -> i32 {
    let ok = step(
        root,
        "check",
        "cargo",
        &["check", "--workspace", "--all-targets"],
    );
    i32::from(!ok)
}

fn cmd_lint(root: &std::path::Path) -> i32 {
    let mut ok = true;
    ok &= step(root, "fmt", "cargo", &["fmt", "--all", "--", "--check"]);
    ok &= step(
        root,
        "clippy",
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    );
    i32::from(!ok)
}

fn cmd_test(root: &std::path::Path, args: &[String]) -> i32 {
    let mut all = false;
    let mut changed = false;
    let mut positional: Vec<&str> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--all" => all = true,
            "--changed" => changed = true,
            other if other.starts_with('-') => {
                eprintln!("opção desconhecida para test: {other}");
                return 2;
            }
            other => positional.push(other),
        }
    }
    if all && changed {
        eprintln!("use --all ou --changed, não os dois");
        return 2;
    }
    if (all || changed) && !positional.is_empty() {
        eprintln!("--all/--changed não aceitam crate ou nome de teste");
        return 2;
    }

    if all {
        return test_all(root);
    }
    if changed {
        return test_changed(root);
    }

    let Some(crate_name) = positional.first() else {
        eprintln!("uso: cargo xtask test <crate> [nome] | --changed | --all");
        return 2;
    };
    let ws = workspace::load_workspace(root);
    if !ws.contains(crate_name) {
        eprintln!("crate desconhecido: {crate_name}");
        eprintln!("crates: {}", ws.names().join(", "));
        return 2;
    }
    let mut cmd: Vec<String> = vec!["test".into(), "-p".into(), crate_name.to_string()];
    if let Some(filter) = positional.get(1) {
        cmd.push((*filter).to_string());
    }
    let ok = process::run_step(root, "test", "cargo", &cmd);
    i32::from(!ok)
}

fn test_all(root: &std::path::Path) -> i32 {
    let cargo_ok = step(root, "test-all", "cargo", &["test", "--workspace"]);
    let map = workspace::load_test_map(root);
    let filters = map.all_test262_folders();
    let t262_ok = if filters.is_empty() {
        true
    } else {
        match t262::run_filters(root, &filters, t262::Engine::default_engine(), false) {
            Ok(ok) => ok,
            Err(err) => {
                eprintln!("t262: {err}");
                false
            }
        }
    };
    i32::from(!(cargo_ok && t262_ok))
}

fn test_changed(root: &std::path::Path) -> i32 {
    let changed = match workspace::changed_files(root) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("não foi possível obter arquivos alterados: {err}");
            return 1;
        }
    };
    let ws = workspace::load_workspace(root);
    let map = workspace::load_test_map(root);
    let plan = workspace::plan_changed(&ws, &map, &changed);

    println!("arquivos alterados: {}", changed.len());
    if plan.crates.is_empty() {
        println!("crates afetados: nenhum");
    } else {
        println!("crates afetados: {}", plan.crates.join(", "));
    }
    if !plan.t262_filters.is_empty() {
        println!("test262 afetado: {}", plan.t262_filters.join(", "));
    }
    for note in &plan.notes {
        println!("nota: {note}");
    }
    if plan.crates.is_empty() && plan.t262_filters.is_empty() {
        println!("resumo: nada a testar");
        return 0;
    }

    let mut ok = true;
    if !plan.crates.is_empty() {
        let mut cmd: Vec<String> = vec!["test".into()];
        for name in &plan.crates {
            cmd.push("-p".into());
            cmd.push(name.clone());
        }
        ok &= process::run_step(root, "test-changed", "cargo", &cmd);
    }
    if !plan.t262_filters.is_empty() {
        match t262::run_filters(
            root,
            &plan.t262_filters,
            t262::Engine::default_engine(),
            false,
        ) {
            Ok(t262_ok) => ok &= t262_ok,
            Err(err) => {
                eprintln!("t262: {err}");
                ok = false;
            }
        }
    }
    i32::from(!ok)
}

fn cmd_t262(root: &std::path::Path, args: &[String]) -> i32 {
    let mut engine_name = std::env::var("ATOM_T262_ENGINE").unwrap_or_else(|_| "node".into());
    let mut update = false;
    let mut filter: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--update-allowlist" => update = true,
            "--engine" => {
                i += 1;
                let Some(name) = args.get(i) else {
                    eprintln!("--engine requer um valor");
                    return 2;
                };
                engine_name = name.clone();
            }
            other if other.starts_with("--engine=") => {
                engine_name = other["--engine=".len()..].to_string();
            }
            other if other.starts_with('-') => {
                eprintln!("opção desconhecida para t262: {other}");
                return 2;
            }
            other => {
                if filter.is_some() {
                    eprintln!("t262 aceita apenas um filtro");
                    return 2;
                }
                filter = Some(other.to_string());
            }
        }
        i += 1;
    }
    let Some(filter) = filter else {
        eprintln!("uso: cargo xtask t262 <filtro> [--engine node] [--update-allowlist]");
        return 2;
    };
    let engine = match t262::Engine::parse(&engine_name) {
        Ok(engine) => engine,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    match t262::run_filters(root, &[filter], engine, update) {
        Ok(ok) => i32::from(!ok),
        Err(err) => {
            eprintln!("t262: {err}");
            1
        }
    }
}

fn cmd_project(root: &std::path::Path, args: &[String]) -> i32 {
    if args.first().map(String::as_str) != Some("sync") {
        eprintln!("uso: cargo xtask project sync [--dry-run]");
        return 2;
    }
    for arg in &args[1..] {
        if arg != "--dry-run" {
            eprintln!("opção desconhecida para project sync: {arg}");
            return 2;
        }
    }
    let mut cmd = std::process::Command::new("node");
    cmd.arg("xtask/src/project_sync.mjs");
    for arg in &args[1..] {
        cmd.arg(arg);
    }
    match cmd.current_dir(root).status() {
        Ok(status) if status.success() => 0,
        Ok(status) => status.code().unwrap_or(1),
        Err(err) => {
            eprintln!("falha ao executar node: {err}");
            1
        }
    }
}
