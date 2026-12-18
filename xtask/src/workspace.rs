//! Descoberta do workspace, grafo de dependências entre crates, parsing de
//! `Cargo.toml`/`tests/map.toml`, arquivos alterados via git e seleção de testes.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateInfo {
    pub name: String,
    pub deps: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Workspace {
    pub crates: Vec<CrateInfo>,
}

impl Workspace {
    pub fn contains(&self, name: &str) -> bool {
        self.crates.iter().any(|c| c.name == name)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.crates.iter().map(|c| c.name.clone()).collect();
        names.sort();
        names
    }

    /// Crates alterados mais todos os que dependem deles transitivamente.
    pub fn reverse_closure(&self, changed: &[String]) -> Vec<String> {
        let known: BTreeSet<&str> = self.crates.iter().map(|c| c.name.as_str()).collect();
        let mut selected: BTreeSet<String> = changed
            .iter()
            .filter(|name| known.contains(name.as_str()))
            .cloned()
            .collect();
        loop {
            let mut grew = false;
            for krate in &self.crates {
                if selected.contains(&krate.name) {
                    continue;
                }
                if krate
                    .deps
                    .iter()
                    .any(|dep| known.contains(dep.as_str()) && selected.contains(dep))
                {
                    selected.insert(krate.name.clone());
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        selected.into_iter().collect()
    }
}

pub fn find_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask deve ficar na raiz do workspace")
        .to_path_buf()
}

pub fn load_workspace(root: &Path) -> Workspace {
    let mut manifests: Vec<PathBuf> = Vec::new();
    let crates_dir = root.join("crates");
    if let Ok(entries) = fs::read_dir(&crates_dir) {
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let manifest = dir.join("Cargo.toml");
            if manifest.is_file() {
                manifests.push(manifest);
            }
        }
    }
    let xtask_manifest = root.join("xtask").join("Cargo.toml");
    if xtask_manifest.is_file() {
        manifests.push(xtask_manifest);
    }

    let mut crates = Vec::new();
    for manifest in manifests {
        let Ok(text) = fs::read_to_string(&manifest) else {
            continue;
        };
        let (name, deps) = parse_cargo_toml(&text);
        if let Some(name) = name {
            crates.push(CrateInfo { name, deps });
        }
    }
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    Workspace { crates }
}

/// Extrai nome do pacote e nomes de dependências de um `Cargo.toml` simples.
pub fn parse_cargo_toml(text: &str) -> (Option<String>, Vec<String>) {
    let mut name = None;
    let mut deps = Vec::new();
    let mut section = String::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            if let Some(dep) = section.strip_prefix("dependencies.") {
                deps.push(dep.trim().trim_matches('"').to_string());
            } else if let Some(dep) = section.strip_prefix("dev-dependencies.") {
                deps.push(dep.trim().trim_matches('"').to_string());
            } else if let Some(dep) = section.strip_prefix("build-dependencies.") {
                deps.push(dep.trim().trim_matches('"').to_string());
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"');
        let value = value.trim();
        if section == "package" && key == "name" {
            name = Some(value.trim_matches('"').to_string());
        } else if matches!(
            section.as_str(),
            "dependencies" | "dev-dependencies" | "build-dependencies"
        ) {
            deps.push(key.to_string());
        }
    }
    (name, deps)
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleMap {
    pub name: String,
    pub crate_name: String,
    pub test262: Vec<String>,
    pub fixtures: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TestMap {
    pub modules: Vec<ModuleMap>,
}

impl TestMap {
    pub fn all_test262_folders(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        for module in &self.modules {
            for folder in &module.test262 {
                out.insert(folder.clone());
            }
        }
        out.into_iter().collect()
    }

    pub fn folders_for_crates(&self, crates: &[String]) -> Vec<String> {
        let selected: BTreeSet<&str> = crates.iter().map(String::as_str).collect();
        let mut out = BTreeSet::new();
        for module in &self.modules {
            if selected.contains(module.crate_name.as_str()) {
                for folder in &module.test262 {
                    out.insert(folder.clone());
                }
            }
        }
        out.into_iter().collect()
    }

    pub fn crates_for_fixture(&self, path: &str) -> Vec<String> {
        let path = normalize_path(path);
        let mut out = BTreeSet::new();
        for module in &self.modules {
            for fixture in &module.fixtures {
                let prefix = normalize_path(fixture);
                let prefix = prefix.trim_end_matches('/');
                if path == prefix || path.starts_with(&format!("{prefix}/")) {
                    out.insert(module.crate_name.clone());
                }
            }
        }
        out.into_iter().collect()
    }
}

pub fn load_test_map(root: &Path) -> TestMap {
    let path = root.join("tests").join("map.toml");
    match fs::read_to_string(path) {
        Ok(text) => parse_test_map(&text),
        Err(_) => TestMap::default(),
    }
}

pub fn parse_test_map(text: &str) -> TestMap {
    let mut modules: Vec<ModuleMap> = Vec::new();
    let mut current: Option<ModuleMap> = None;
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = strip_comment(lines[i]).trim();
        i += 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if let Some(module) = current.take() {
                modules.push(module);
            }
            let section = line[1..line.len() - 1].trim();
            if let Some(name) = section.strip_prefix("modules.") {
                let name = name.trim().trim_matches('"').to_string();
                current = Some(ModuleMap {
                    crate_name: name.clone(),
                    name,
                    test262: Vec::new(),
                    fixtures: Vec::new(),
                });
            }
            continue;
        }
        let Some(module) = current.as_mut() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let mut value = value.trim().to_string();
        if key == "crate" {
            module.crate_name = value.trim_matches('"').to_string();
        } else if key == "test262" || key == "fixtures" {
            if value.starts_with('[') && !value.contains(']') {
                while i < lines.len() {
                    let next = strip_comment(lines[i]).trim().to_string();
                    i += 1;
                    value.push(' ');
                    value.push_str(&next);
                    if next.contains(']') {
                        break;
                    }
                }
            }
            let items = parse_string_array(&value);
            if key == "test262" {
                module.test262 = items;
            } else {
                module.fixtures = items;
            }
        }
    }
    if let Some(module) = current.take() {
        modules.push(module);
    }
    TestMap { modules }
}

fn parse_string_array(text: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut value = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        value.push(escaped);
                    }
                }
                other => value.push(other),
            }
        }
        items.push(value);
    }
    items
}

pub fn changed_files(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args([
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain",
            "--untracked-files=all",
        ])
        .current_dir(root)
        .output()
        .map_err(|err| format!("falha ao executar git: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_git_status(&text))
}

pub fn parse_git_status(text: &str) -> Vec<String> {
    let mut files = Vec::new();
    for line in text.lines() {
        if line.len() < 4 {
            continue;
        }
        let mut path = &line[3..];
        if let Some(idx) = path.find(" -> ") {
            path = &path[idx + 4..];
        }
        let path = path.trim().trim_matches('"').replace('\\', "/");
        let path = path.trim_end_matches('/').to_string();
        if !path.is_empty() {
            files.push(path);
        }
    }
    files
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub crates: Vec<String>,
    pub t262_filters: Vec<String>,
    pub notes: Vec<String>,
}

pub fn plan_changed(ws: &Workspace, map: &TestMap, changed: &[String]) -> Selection {
    let mut direct: BTreeSet<String> = BTreeSet::new();
    let mut force_all = false;
    let mut test262_changed = false;
    let mut notes = Vec::new();

    for raw in changed {
        let path = normalize_path(raw);
        if path == "Cargo.toml"
            || path == "Cargo.lock"
            || path.starts_with(".cargo/")
            || path == "tests/map.toml"
        {
            force_all = true;
            continue;
        }
        if let Some(rest) = path.strip_prefix("crates/") {
            if let Some(segment) = rest.split('/').next() {
                if ws.contains(segment) {
                    direct.insert(segment.to_string());
                } else {
                    notes.push(format!("crate desconhecido em {path}"));
                }
            }
            continue;
        }
        if path.starts_with("xtask/") || path == "xtask" {
            if ws.contains("xtask") {
                direct.insert("xtask".to_string());
            }
            continue;
        }
        if path == "tests/test262"
            || path.starts_with("tests/test262/")
            || path == "tests/t262"
            || path.starts_with("tests/t262/")
        {
            test262_changed = true;
            continue;
        }
        if path.starts_with("tests/fixtures/") {
            let mapped = map.crates_for_fixture(&path);
            if mapped.is_empty() {
                if path != "tests/fixtures/README.md" {
                    notes.push(format!("fixture não mapeada em tests/map.toml: {path}"));
                }
            } else {
                direct.extend(mapped);
            }
            continue;
        }
        if path.starts_with("js/node/") {
            if ws.contains("atom_node") {
                direct.insert("atom_node".to_string());
            }
            continue;
        }
        // docs/, bench/, .github/, README, dotfiles: não afetam testes.
    }

    let changed_crates: Vec<String> = if force_all {
        ws.names()
    } else {
        direct.into_iter().collect()
    };
    let crates = ws.reverse_closure(&changed_crates);
    let mut t262_set: BTreeSet<String> = map.folders_for_crates(&crates).into_iter().collect();
    if test262_changed {
        for folder in map.all_test262_folders() {
            t262_set.insert(folder);
        }
    }
    if force_all {
        for folder in map.all_test262_folders() {
            t262_set.insert(folder);
        }
    }
    Selection {
        crates,
        t262_filters: t262_set.into_iter().collect(),
        notes,
    }
}

pub fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

/// Utilitário para testes: monta um Workspace a partir de `(nome, deps)`.
#[cfg(test)]
pub fn workspace_from(pairs: &[(&str, &[&str])]) -> Workspace {
    let mut crates: Vec<CrateInfo> = pairs
        .iter()
        .map(|(name, deps)| CrateInfo {
            name: (*name).to_string(),
            deps: deps.iter().map(|d| (*d).to_string()).collect(),
        })
        .collect();
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    Workspace { crates }
}
