//! Execução de comandos externos com captura de saída, resumo e extração das
//! primeiras falhas (no máximo 5), gravando o log completo em `target/xtask/`.

use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TestSummary {
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
    pub binaries: u32,
}

pub fn run_step(root: &Path, label: &str, program: &str, args: &[String]) -> bool {
    let display_args = if args.is_empty() {
        String::new()
    } else {
        format!(" {}", args.join(" "))
    };
    println!("==> {label}: {program}{display_args}");
    let output = Command::new(program).args(args).current_dir(root).output();
    let (success, stdout, stderr, spawn_err) = match output {
        Ok(out) => (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            None,
        ),
        Err(err) => (
            false,
            String::new(),
            String::new(),
            Some(format!("falha ao executar `{program}`: {err}")),
        ),
    };
    let combined = if stderr.is_empty() {
        stdout.clone()
    } else if stdout.is_empty() {
        stderr.clone()
    } else {
        format!("{stdout}\n{stderr}")
    };
    let log_path = write_log(root, label, &combined, spawn_err.as_deref());

    if success {
        if let Some(summary) = parse_test_summary(&combined) {
            println!(
                "[ok] {label}: {} passed, {} failed, {} ignored",
                summary.passed, summary.failed, summary.ignored
            );
        } else {
            println!("[ok] {label}: concluído");
        }
        return true;
    }

    println!("[falhou] {label}");
    if let Some(summary) = parse_test_summary(&combined) {
        println!(
            "resumo: {} passed, {} failed, {} ignored",
            summary.passed, summary.failed, summary.ignored
        );
    } else {
        println!("resumo: comando falhou");
    }
    if let Some(err) = &spawn_err {
        println!("falha 1:\n{err}");
    }
    let failures = extract_failures(&combined);
    for (idx, block) in failures.iter().take(5).enumerate() {
        println!("falha {}:\n{}", idx + 1, block);
    }
    if failures.len() > 5 {
        println!("... e mais {} falha(s) no log completo", failures.len() - 5);
    }
    if failures.is_empty() && spawn_err.is_none() {
        println!("detalhes não extraídos; veja o log completo");
    }
    if let Some(path) = log_path {
        println!("log completo: {}", path.display());
    }
    false
}

fn write_log(
    root: &Path,
    label: &str,
    content: &str,
    spawn_err: Option<&str>,
) -> Option<std::path::PathBuf> {
    let dir = root.join("target").join("xtask");
    if fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let safe: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{safe}.log"));
    let mut text = String::new();
    if let Some(err) = spawn_err {
        text.push_str(err);
        text.push('\n');
    }
    text.push_str(content);
    fs::write(&path, text).ok()?;
    Some(path)
}

/// Soma as linhas `test result:` de todas as execuções do cargo test.
pub fn parse_test_summary(output: &str) -> Option<TestSummary> {
    let mut summary = TestSummary::default();
    let mut found = false;
    for line in output.lines() {
        let line = line.trim();
        if !line.starts_with("test result:") {
            continue;
        }
        found = true;
        summary.binaries += 1;
        summary.passed += number_before(line, "passed");
        summary.failed += number_before(line, "failed");
        summary.ignored += number_before(line, "ignored");
    }
    found.then_some(summary)
}

fn number_before(line: &str, word: &str) -> u64 {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for (i, token) in tokens.iter().enumerate() {
        let clean = token.trim_end_matches(';');
        if clean != word || i == 0 {
            continue;
        }
        if let Ok(n) = tokens[i - 1].trim_end_matches('.').parse::<u64>() {
            return n;
        }
    }
    0
}

/// Extrai blocos de falha de saída do cargo test ou do compilador/clippy.
/// Limita a extração aos blocos; a impressão mostra no máximo 5.
pub fn extract_failures(output: &str) -> Vec<String> {
    let test_blocks = extract_test_blocks(output);
    if !test_blocks.is_empty() {
        return test_blocks;
    }
    extract_error_blocks(output)
}

fn extract_test_blocks(output: &str) -> Vec<String> {
    let lines: Vec<&str> = output.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with("---- ") && line.ends_with(" ----") {
            let start = i;
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if (next.starts_with("---- ") && next.ends_with(" ----"))
                    || next == "failures:"
                    || next.starts_with("test result:")
                {
                    break;
                }
                i += 1;
            }
            let mut block: Vec<&str> = lines[start..i].to_vec();
            while block.last().is_some_and(|l| l.trim().is_empty()) {
                block.pop();
            }
            blocks.push(block.join("\n"));
        } else {
            i += 1;
        }
    }
    blocks
}

fn extract_error_blocks(output: &str) -> Vec<String> {
    let lines: Vec<&str> = output.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        let is_error = trimmed.starts_with("error[")
            || trimmed.starts_with("error:")
            || trimmed.starts_with("error(");
        if !is_error {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < lines.len() {
            let t = lines[i].trim_start();
            if t.starts_with("error[")
                || t.starts_with("error:")
                || t.starts_with("error(")
                || t.starts_with("warning:")
                || t.starts_with("Some errors have detailed")
                || t.starts_with("For more information about")
                || t.starts_with("test result:")
            {
                break;
            }
            i += 1;
        }
        let mut block: Vec<&str> = lines[start..i].to_vec();
        while block.last().is_some_and(|l| l.trim().is_empty()) {
            block.pop();
        }
        blocks.push(block.join("\n"));
    }
    if blocks.is_empty() {
        for line in lines {
            let t = line.trim();
            if !t.is_empty()
                && (t.contains("error") || t.contains("FAILED") || t.contains("panicked"))
            {
                blocks.push(t.to_string());
                if blocks.len() >= 5 {
                    break;
                }
            }
        }
    }
    blocks
}
