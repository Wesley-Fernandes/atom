//! Execução de um caso do test262 em uma variante (sloppy/strict/module/raw)
//! usando o Node como motor, via runner JS embutido no xtask.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::meta::Metadata;

const NODE_RUNNER_SOURCE: &str = include_str!("node_runner.mjs");
static JOB_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Sloppy,
    Strict,
    Module,
    Raw,
    RawModule,
}

impl Variant {
    pub fn label(self) -> &'static str {
        match self {
            Variant::Sloppy => "sloppy",
            Variant::Strict => "strict",
            Variant::Module => "module",
            Variant::Raw => "raw",
            Variant::RawModule => "raw+module",
        }
    }
}

pub fn variants_for(meta: &Metadata) -> Vec<Variant> {
    let module = meta.has_flag("module");
    let raw = meta.has_flag("raw");
    if module && raw {
        vec![Variant::RawModule]
    } else if module {
        vec![Variant::Module]
    } else if raw {
        vec![Variant::Raw]
    } else if meta.has_flag("onlyStrict") {
        vec![Variant::Strict]
    } else if meta.has_flag("noStrict") {
        vec![Variant::Sloppy]
    } else {
        vec![Variant::Sloppy, Variant::Strict]
    }
}

#[derive(Debug, Clone)]
pub struct TestCase {
    pub rel: String,
    pub path: PathBuf,
    pub meta: Metadata,
}

pub fn ensure_runner(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join("target").join("xtask");
    fs::create_dir_all(&dir).map_err(|e| format!("falha ao criar target/xtask: {e}"))?;
    let path = dir.join("t262-node-runner.mjs");
    let current = fs::read_to_string(&path).unwrap_or_default();
    if current != NODE_RUNNER_SOURCE {
        fs::write(&path, NODE_RUNNER_SOURCE)
            .map_err(|e| format!("falha ao gravar runner do test262: {e}"))?;
    }
    Ok(path)
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn build_job(root: &Path, case: &TestCase, variant: Variant, timeout_ms: u64) -> String {
    let harness = slash_path(&root.join("tests").join("test262").join("harness"));
    let test_file = slash_path(&case.path);
    let includes: Vec<String> = case
        .meta
        .includes
        .iter()
        .map(|item| format!("\"{}\"", json_escape(item)))
        .collect();
    let strict = variant == Variant::Strict;
    let module = matches!(variant, Variant::Module | Variant::RawModule);
    let raw = matches!(variant, Variant::Raw | Variant::RawModule);
    let asynchronous = case.meta.has_flag("async");
    format!(
        "{{\"testFile\":\"{}\",\"harnessDir\":\"{}\",\"includes\":[{}],\"strict\":{},\"module\":{},\"raw\":{},\"async\":{},\"timeoutMs\":{}}}",
        json_escape(&test_file),
        json_escape(&harness),
        includes.join(","),
        strict,
        module,
        raw,
        asynchronous,
        timeout_ms
    )
}

pub fn run_variant(
    root: &Path,
    case: &TestCase,
    variant: Variant,
    timeout_ms: u64,
) -> Result<(), String> {
    let runner = ensure_runner(root)?;
    let jobs_dir = root.join("target").join("xtask").join("t262-jobs");
    fs::create_dir_all(&jobs_dir).map_err(|e| format!("falha ao criar pasta de jobs: {e}"))?;
    let job_id = JOB_COUNTER.fetch_add(1, Ordering::SeqCst);
    let job_path = jobs_dir.join(format!("{}-{}.json", std::process::id(), job_id));
    let job_json = build_job(root, case, variant, 5000);
    fs::write(&job_path, job_json).map_err(|e| format!("falha ao gravar job: {e}"))?;

    let mut cmd = Command::new("node");
    cmd.args(["--experimental-vm-modules", "--expose-gc", "--no-warnings"])
        .arg(&runner)
        .arg(&job_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = run_with_timeout(cmd, Duration::from_millis(timeout_ms));
    let _ = fs::remove_file(&job_path);

    let (stdout, stderr, timed_out) = output?;
    if timed_out {
        return Err(format!("timeout após {timeout_ms} ms"));
    }
    let parsed = parse_runner_output(&stdout).ok_or_else(|| {
        let snippet = stderr.trim();
        if snippet.is_empty() {
            "runner do Node não retornou T262_RESULT".to_string()
        } else {
            format!("runner do Node falhou: {}", first_line(snippet))
        }
    })?;
    evaluate_result(case, &parsed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunnerResult {
    pub status: String,
    pub phase: String,
    pub name: String,
    pub message: String,
}

fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or(text)
        .chars()
        .take(300)
        .collect()
}

pub(crate) fn evaluate_result(case: &TestCase, result: &RunnerResult) -> Result<(), String> {
    let expected = case.meta.negative.as_ref();
    if result.status == "pass" {
        return match expected {
            None => Ok(()),
            Some(neg) => Err(format!("esperava {} em {}, mas passou", neg.ty, neg.phase)),
        };
    }
    match expected {
        None => Err(format!(
            "{}: {} (fase {})",
            result.name, result.message, result.phase
        )),
        Some(neg) => {
            if result.phase != neg.phase {
                return Err(format!(
                    "erro em fase {}, esperada {} ({}: {})",
                    result.phase, neg.phase, result.name, result.message
                ));
            }
            if !neg.ty.is_empty() && result.name != neg.ty {
                return Err(format!(
                    "erro {}, esperado {} em {} ({})",
                    result.name, neg.ty, neg.phase, result.message
                ));
            }
            Ok(())
        }
    }
}

pub(crate) fn parse_runner_output(stdout: &str) -> Option<RunnerResult> {
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.starts_with("T262_RESULT:"))?;
    let json = &line["T262_RESULT:".len()..];
    Some(RunnerResult {
        status: json_string_field(json, "status").unwrap_or_default(),
        phase: json_string_field(json, "phase").unwrap_or_default(),
        name: json_string_field(json, "name").unwrap_or_default(),
        message: json_string_field(json, "message").unwrap_or_default(),
    })
}

pub fn json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)?;
    let rest = &json[start + needle.len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000c}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    if let Some(c) = char::from_u32(code) {
                        out.push(c);
                    } else {
                        out.push('\u{fffd}');
                    }
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Result<(String, String, bool), String> {
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("falha ao executar node: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });

    let started = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(err) => {
                let _ = child.kill();
                return Err(format!("falha ao aguardar node: {err}"));
            }
        }
    }
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Ok((stdout, stderr, timed_out))
}
