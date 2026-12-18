//! Execução de benchmarks do ATOM contra baselines (`node`, `node --jitless`,
//! `bun` e, quando existir, o binário `atom`), com aquecimento e medianas.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

struct Benchmark {
    name: &'static str,
    script: &'static str,
    startup: bool,
    runs: usize,
}

const BENCHMARKS: &[Benchmark] = &[
    Benchmark {
        name: "startup",
        script: "startup.js",
        startup: true,
        runs: 15,
    },
    Benchmark {
        name: "richards",
        script: "richards.js",
        startup: false,
        runs: 5,
    },
    Benchmark {
        name: "deltablue",
        script: "deltablue.js",
        startup: false,
        runs: 5,
    },
    Benchmark {
        name: "raytrace",
        script: "raytrace.js",
        startup: false,
        runs: 5,
    },
    Benchmark {
        name: "splay",
        script: "splay.js",
        startup: false,
        runs: 5,
    },
    Benchmark {
        name: "navier-stokes",
        script: "navier-stokes.js",
        startup: false,
        runs: 5,
    },
];

struct Engine {
    id: &'static str,
    program: String,
    args: Vec<String>,
    version: String,
}

#[derive(Debug, Clone)]
struct Metrics {
    median_ms: f64,
    min_ms: f64,
    max_ms: f64,
    samples: Vec<f64>,
}

#[derive(Debug, Clone)]
struct Record {
    benchmark: String,
    engine: String,
    metrics: Metrics,
}

pub fn run_cli(root: &Path, args: &[String]) -> i32 {
    let mut update_baseline = false;
    let mut names: Vec<&str> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--update-baseline" => update_baseline = true,
            other if other.starts_with('-') => {
                eprintln!("opção desconhecida para bench: {other}");
                return 2;
            }
            other => names.push(other),
        }
    }
    if names.len() != 1 {
        eprintln!("uso: cargo xtask bench <nome|all> [--update-baseline]");
        return 2;
    }
    let selection: Vec<&Benchmark> = if names[0] == "all" {
        BENCHMARKS.iter().collect()
    } else {
        match BENCHMARKS.iter().find(|b| b.name == names[0]) {
            Some(bench) => vec![bench],
            None => {
                let all: Vec<&str> = BENCHMARKS.iter().map(|b| b.name).collect();
                eprintln!(
                    "benchmark desconhecido: {} (disponíveis: {}, all)",
                    names[0],
                    all.join(", ")
                );
                return 2;
            }
        }
    };
    if update_baseline && names[0] != "all" {
        eprintln!("--update-baseline requer `all` para manter o baseline completo");
        return 2;
    }

    let engines = available_engines(root);
    if engines.is_empty() {
        eprintln!("nenhum motor disponível para benchmarks");
        return 1;
    }
    for engine in &engines {
        println!("motor: {} ({})", engine.id, engine.version);
    }

    let mut records: Vec<Record> = Vec::new();
    let mut failed = false;
    for bench in &selection {
        for engine in &engines {
            println!("==> bench {} [{}]", bench.name, engine.id);
            match measure(root, bench, engine) {
                Ok(metrics) => {
                    println!(
                        "    mediana {:.1} ms (min {:.1}, max {:.1}, {} execuções)",
                        metrics.median_ms,
                        metrics.min_ms,
                        metrics.max_ms,
                        metrics.samples.len()
                    );
                    records.push(Record {
                        benchmark: bench.name.to_string(),
                        engine: engine.id.to_string(),
                        metrics,
                    });
                }
                Err(err) => {
                    eprintln!("    falhou: {err}");
                    failed = true;
                }
            }
        }
    }

    print_table(&records);
    if failed {
        eprintln!("bench: houve falha em pelo menos um motor/benchmark");
        return 1;
    }
    if let Err(err) = write_results(root, &selection, &records) {
        eprintln!("bench: falha ao gravar resultados: {err}");
        return 1;
    }
    if update_baseline {
        if let Err(err) = fs::write(
            root.join("bench").join("baseline.json"),
            baseline_json(&records, &engines),
        ) {
            eprintln!("bench: falha ao gravar bench/baseline.json: {err}");
            return 1;
        }
        println!("baseline atualizado em bench/baseline.json");
    }
    0
}

fn available_engines(root: &Path) -> Vec<Engine> {
    let mut engines = Vec::new();
    if let Some(version) = engine_version("node", &[]) {
        engines.push(Engine {
            id: "node",
            program: "node".to_string(),
            args: Vec::new(),
            version: version.clone(),
        });
        engines.push(Engine {
            id: "node-jitless",
            program: "node".to_string(),
            args: vec!["--jitless".to_string()],
            version: format!("{version} (--jitless)"),
        });
    } else {
        eprintln!("bench: `node` indisponível; node/node-jitless ignorados");
    }
    if let Some(version) = engine_version("bun", &[]) {
        engines.push(Engine {
            id: "bun",
            program: "bun".to_string(),
            args: Vec::new(),
            version,
        });
    } else {
        eprintln!("bench: `bun` indisponível; bun ignorado");
    }
    let atom = std::env::var("ATOM_BIN")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            root.join("target")
                .join("release")
                .join(format!("atom{}", std::env::consts::EXE_SUFFIX))
        });
    if atom.is_file() {
        engines.push(Engine {
            id: "atom",
            program: atom.to_string_lossy().into_owned(),
            args: Vec::new(),
            version: "binário local".to_string(),
        });
    }
    engines
}

fn engine_version(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(text.lines().next().unwrap_or("").to_string())
}

fn measure(root: &Path, bench: &Benchmark, engine: &Engine) -> Result<Metrics, String> {
    let script = root.join("bench").join(bench.script);
    let warmups = if bench.startup { 3 } else { 1 };
    for _ in 0..warmups {
        run_once(&script, engine, bench.startup)?;
    }
    let mut samples = Vec::with_capacity(bench.runs);
    for _ in 0..bench.runs {
        samples.push(run_once(&script, engine, bench.startup)?);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = samples.len();
    let median_ms = if n % 2 == 0 {
        (samples[n / 2 - 1] + samples[n / 2]) / 2.0
    } else {
        samples[n / 2]
    };
    Ok(Metrics {
        median_ms,
        min_ms: samples[0],
        max_ms: samples[n - 1],
        samples,
    })
}

fn run_once(script: &Path, engine: &Engine, startup: bool) -> Result<f64, String> {
    let started = Instant::now();
    let output = Command::new(&engine.program)
        .args(&engine.args)
        .arg(script)
        .output()
        .map_err(|e| format!("falha ao executar {}: {e}", engine.id))?;
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        let detail = first_error_line(&stderr)
            .or_else(|| first_error_line(&stdout))
            .unwrap_or_else(|| format!("exit code {:?}", output.status.code()));
        return Err(detail);
    }
    if startup {
        if !stdout.contains("BENCH_OK") {
            return Err("script de startup não imprimiu BENCH_OK".to_string());
        }
        return Ok(elapsed_ms);
    }
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.starts_with("BENCH_MS "))
        .ok_or_else(|| "script não imprimiu BENCH_MS".to_string())?;
    let value = line["BENCH_MS ".len()..]
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("BENCH_MS inválido: {line}"))?;
    Ok(value)
}

fn first_error_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(240).collect())
}

fn print_table(records: &[Record]) {
    println!();
    println!(
        "{:<15} {:<14} {:>10} {:>10} {:>10}",
        "benchmark", "engine", "mediana_ms", "min_ms", "max_ms"
    );
    for record in records {
        println!(
            "{:<15} {:<14} {:>10.2} {:>10.2} {:>10.2}",
            record.benchmark,
            record.engine,
            record.metrics.median_ms,
            record.metrics.min_ms,
            record.metrics.max_ms
        );
    }
    println!();
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn write_results(root: &Path, selection: &[&Benchmark], records: &[Record]) -> std::io::Result<()> {
    let dir = root.join("bench").join("results");
    fs::create_dir_all(&dir)?;
    for bench in selection {
        let mut json = String::from("{\n");
        let entries: Vec<String> = records
            .iter()
            .filter(|r| r.benchmark == bench.name)
            .map(|r| {
                format!(
                    "    \"{}\": {{ \"median_ms\": {:.3}, \"min_ms\": {:.3}, \"max_ms\": {:.3}, \"runs\": {} }}",
                    r.engine,
                    r.metrics.median_ms,
                    r.metrics.min_ms,
                    r.metrics.max_ms,
                    r.metrics.samples.len()
                )
            })
            .collect();
        json.push_str(&entries.join(",\n"));
        json.push_str("\n}\n");
        fs::write(dir.join(format!("{}.json", bench.name)), json)?;
    }
    Ok(())
}

fn baseline_json(records: &[Record], engines: &[Engine]) -> String {
    let mut out = String::from("{\n  \"schema\": 1,\n  \"engines\": {\n");
    for (idx, engine) in engines.iter().enumerate() {
        let comma = if idx + 1 < engines.len() { "," } else { "" };
        out.push_str(&format!(
            "    \"{}\": \"{}\"{}\n",
            engine.id,
            json_escape(&engine.version),
            comma
        ));
    }
    out.push_str("  },\n  \"benchmarks\": {\n");
    for (b_idx, bench) in BENCHMARKS.iter().enumerate() {
        let entries: Vec<&Record> = records
            .iter()
            .filter(|r| r.benchmark == bench.name)
            .collect();
        if entries.is_empty() {
            continue;
        }
        out.push_str(&format!("    \"{}\": {{\n", bench.name));
        for (idx, record) in entries.iter().enumerate() {
            let comma = if idx + 1 < entries.len() { "," } else { "" };
            let samples: Vec<String> = record
                .metrics
                .samples
                .iter()
                .map(|v| format!("{v:.2}"))
                .collect();
            out.push_str(&format!(
                "      \"{}\": {{ \"median_ms\": {:.2}, \"min_ms\": {:.2}, \"max_ms\": {:.2}, \"samples\": [{}] }}{}\n",
                record.engine,
                record.metrics.median_ms,
                record.metrics.min_ms,
                record.metrics.max_ms,
                samples.join(", "),
                comma
            ));
        }
        let bench_comma = if b_idx + 1 < BENCHMARKS.len() {
            ","
        } else {
            ""
        };
        out.push_str(&format!("    }}{bench_comma}\n"));
    }
    out.push_str("  }\n}\n");
    out
}
