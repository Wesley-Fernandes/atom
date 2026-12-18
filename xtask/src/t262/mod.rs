//! Harness do test262: descoberta de testes, metadados, execução por variante
//! e allowlist que só pode crescer (`tests/t262/allow-<engine>.txt`).

pub(crate) mod meta;
pub(crate) mod runner;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use runner::TestCase;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Node,
}

impl Engine {
    pub fn default_engine() -> Engine {
        Engine::Node
    }

    pub fn parse(name: &str) -> Result<Engine, String> {
        match name {
            "node" => Ok(Engine::Node),
            other => Err(format!(
                "engine `{other}` não suportado ainda; use `node` (o adaptador do ATOM entra quando a CLI executar JS)"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        "node"
    }
}

pub fn run_filters(
    root: &Path,
    filters: &[String],
    engine: Engine,
    update: bool,
) -> Result<bool, String> {
    let test_root = root.join("tests").join("test262").join("test");
    let harness_dir = root.join("tests").join("test262").join("harness");
    if !test_root.is_dir() || !harness_dir.is_dir() {
        return Err(
            "submódulo tests/test262 ausente; rode `git submodule update --init --depth 1 tests/test262`"
                .to_string(),
        );
    }
    let normalized: Vec<String> = filters.iter().map(|f| normalize_filter(f)).collect();
    let discovered = discover_tests(&test_root)?;
    let mut selected = Vec::new();
    for (rel, path) in discovered {
        if !normalized.iter().any(|f| matches_filter(&rel, f)) {
            continue;
        }
        let source = fs::read_to_string(&path)
            .map_err(|e| format!("falha ao ler {}: {e}", path.display()))?;
        let metadata = meta::parse_metadata(&source);
        selected.push(TestCase {
            rel,
            path,
            meta: metadata,
        });
    }
    if selected.is_empty() {
        return Err(format!(
            "nenhum teste encontrado para filtro(s): {}",
            normalized.join(", ")
        ));
    }
    println!(
        "t262: {} teste(s), filtro(s) [{}], engine={}{}",
        selected.len(),
        normalized.join(", "),
        engine.name(),
        if update {
            " (atualizando allowlist)"
        } else {
            ""
        }
    );

    let allowlist_path = allowlist_path(root, engine);
    let existing = read_allowlist(&allowlist_path)?;

    let mut passed: Vec<String> = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();

    for case in &selected {
        if case.meta.has_flag("CanBlockIsFalse") {
            skipped.push((case.rel.clone(), "flag CanBlockIsFalse".to_string()));
            continue;
        }
        if case.meta.has_feature("IsHTMLDDA") {
            skipped.push((case.rel.clone(), "feature IsHTMLDDA".to_string()));
            continue;
        }
        if engine == Engine::Node && case.meta.has_feature("tail-call-optimization") {
            skipped.push((
                case.rel.clone(),
                "feature tail-call-optimization (Node/V8 não implementa TCO)".to_string(),
            ));
            continue;
        }
        if case.meta.has_feature("source-phase-imports") {
            skipped.push((
                case.rel.clone(),
                "feature source-phase-imports (não suportada pelo runner Node)".to_string(),
            ));
            continue;
        }
        let variants = runner::variants_for(&case.meta);
        let mut failure: Option<String> = None;
        for variant in variants {
            if let Err(reason) = runner::run_variant(root, case, variant, 15_000) {
                failure = Some(format!("[{}] {}", variant.label(), reason));
                break;
            }
        }
        match failure {
            None => passed.push(case.rel.clone()),
            Some(reason) => failed.push((case.rel.clone(), reason)),
        }
    }

    println!(
        "resumo: {} passed, {} failed, {} skipped ({} total)",
        passed.len(),
        failed.len(),
        skipped.len(),
        selected.len()
    );
    for (idx, (rel, reason)) in failed.iter().take(5).enumerate() {
        println!("falha {}: {rel}: {reason}", idx + 1);
    }
    if failed.len() > 5 {
        println!("... e mais {} falha(s)", failed.len() - 5);
    }

    let regressions = find_regressions(&failed, &existing);
    let new_passes = passed.iter().filter(|rel| !existing.contains(*rel)).count();
    if !regressions.is_empty() {
        println!(
            "regressões na allowlist {}: {}",
            allowlist_path.display(),
            regressions.len()
        );
        for (idx, (rel, reason)) in regressions.iter().take(5).enumerate() {
            println!("regressão {}: {rel}: {reason}", idx + 1);
        }
    }

    if update {
        if !regressions.is_empty() {
            println!("allowlist NÃO foi alterada: a lista só pode crescer");
            return Ok(false);
        }
        let (updated, added) = merge_allowlist(&existing, &passed);
        if added > 0 {
            write_allowlist(&allowlist_path, &updated)?;
            println!(
                "allowlist atualizada: +{} teste(s) em {} (total {})",
                added,
                allowlist_path.display(),
                updated.len()
            );
        } else {
            println!(
                "allowlist inalterada ({} teste(s)): {}",
                updated.len(),
                allowlist_path.display()
            );
        }
        Ok(true)
    } else {
        if new_passes > 0 {
            println!(
                "nota: {new_passes} teste(s) passaram e ainda não estão na allowlist (use --update-allowlist)"
            );
        }
        println!(
            "allowlist: {} aprovado(s), {} regressão(ões), {} falha(s) ainda não aprovada(s)",
            existing.len().saturating_sub(
                existing
                    .iter()
                    .filter(|rel| failed.iter().any(|(f, _)| f == *rel))
                    .count()
            ),
            regressions.len(),
            failed.len().saturating_sub(regressions.len())
        );
        Ok(regressions.is_empty())
    }
}

/// Testes que já estavam aprovados e agora falharam (regressões).
pub(crate) fn find_regressions<'a>(
    failed: &'a [(String, String)],
    existing: &BTreeSet<String>,
) -> Vec<&'a (String, String)> {
    failed
        .iter()
        .filter(|(rel, _)| existing.contains(rel))
        .collect()
}

/// A allowlist só cresce: acrescenta os testes que passaram e nunca remove.
pub(crate) fn merge_allowlist(
    existing: &BTreeSet<String>,
    passed: &[String],
) -> (BTreeSet<String>, usize) {
    let mut updated = existing.clone();
    let old_len = updated.len();
    for rel in passed {
        updated.insert(rel.clone());
    }
    let added = updated.len() - old_len;
    (updated, added)
}

pub(crate) fn normalize_filter(filter: &str) -> String {
    filter
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string()
}

/// Casa por prefixo de caminho (pasta ou arquivo), sem confundir
/// `language/...` com `annexB/language/...`.
pub(crate) fn matches_filter(rel: &str, filter: &str) -> bool {
    if filter.is_empty() {
        return false;
    }
    if rel == filter {
        return true;
    }
    rel.strip_prefix(filter)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn discover_tests(test_root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    walk_dir(test_root, test_root, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn walk_dir(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("falha ao ler {}: {e}", dir.display()))?;
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("falha ao ler tipo de {}: {e}", path.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if file_type.is_dir() {
            if name.contains("_FIXTURE") {
                continue;
            }
            walk_dir(base, &path, out)?;
        } else if file_type.is_file() {
            if name.contains("_FIXTURE") {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("js") {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(base) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                out.push((rel, path));
            }
        }
    }
    Ok(())
}

fn allowlist_path(root: &Path, engine: Engine) -> PathBuf {
    root.join("tests")
        .join("t262")
        .join(format!("allow-{}.txt", engine.name()))
}

fn read_allowlist(path: &Path) -> Result<BTreeSet<String>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(err) => return Err(format!("falha ao ler {}: {err}", path.display())),
    };
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect())
}

fn write_allowlist(path: &Path, entries: &BTreeSet<String>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("falha ao criar {}: {e}", parent.display()))?;
    }
    let mut text = String::new();
    for entry in entries {
        text.push_str(entry);
        text.push('\n');
    }
    fs::write(path, text).map_err(|e| format!("falha ao gravar {}: {e}", path.display()))
}
