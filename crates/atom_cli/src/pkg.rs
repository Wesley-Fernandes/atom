use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use atom_parser::{Language, SourceKind, transpile};
use atom_runtime::loader::{ModuleKind, detect_module_kind};

/// Inicializa um projeto JS/TS com `package.json`, `index.ts` e `.gitignore` (`atom init`).
pub fn cmd_init(dir: &Path) -> Result<(), String> {
    let folder_name = dir
        .canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "atom-app".to_string());

    let pkg_path = dir.join("package.json");
    if !pkg_path.exists() {
        let pkg_json = format!(
            "{{\n  \"name\": {:?},\n  \"version\": \"1.0.0\",\n  \"main\": \"index.ts\",\n  \"scripts\": {{\n    \"dev\": \"atom watch index.ts\",\n    \"start\": \"atom index.ts\"\n  }},\n  \"dependencies\": {{}}\n}}\n",
            folder_name.to_ascii_lowercase().replace(' ', "-")
        );
        std::fs::write(&pkg_path, pkg_json)
            .map_err(|e| format!("Falha ao criar package.json: {e}"))?;
        println!("Criado package.json");
    } else {
        println!("package.json ja existe (mantido)");
    }

    let entry_path = dir.join("index.ts");
    if !entry_path.exists() {
        std::fs::write(
            &entry_path,
            "const appName: string = \"ATOM\";\nconsole.log(`Projeto ${appName} iniciado!`);\n",
        )
        .map_err(|e| format!("Falha ao criar index.ts: {e}"))?;
        println!("Criado index.ts");
    }

    let gitignore = dir.join(".gitignore");
    if !gitignore.exists() {
        std::fs::write(&gitignore, "node_modules/\n.atom_cache/\n")
            .map_err(|e| format!("Falha ao criar .gitignore: {e}"))?;
        println!("Criado .gitignore");
    }

    println!("Pronto! Rode: atom index.ts");
    Ok(())
}

/// Instala pacotes do registro npm (`atom i <pkg>` ou `atom i` para ler `package.json`).
pub fn cmd_install(dir: &Path, packages: &[String], dev: bool) -> Result<(), String> {
    let mut visited = HashSet::new();
    let pkg_path = dir.join("package.json");

    if packages.is_empty() {
        if !pkg_path.is_file() {
            return Err("Nenhum pacote especificado e package.json nao encontrado.".to_string());
        }
        let raw = std::fs::read_to_string(&pkg_path)
            .map_err(|e| format!("Falha ao ler package.json: {e}"))?;
        let deps = extract_object_map(&raw, "dependencies");
        let dev_deps = extract_object_map(&raw, "devDependencies");
        if deps.is_empty() && dev_deps.is_empty() {
            println!("Nenhuma dependencia em package.json.");
            return Ok(());
        }
        for name in deps.keys().chain(dev_deps.keys()) {
            install_recursive(dir, name, &mut visited)?;
        }
        return Ok(());
    }

    let mut installed_versions: Vec<(String, String)> = Vec::new();
    for spec in packages {
        let pkg_name = strip_version_spec(spec);
        let ver = install_recursive(dir, &pkg_name, &mut visited)?;
        installed_versions.push((pkg_name, ver));
    }

    if pkg_path.is_file() {
        let section = if dev {
            "devDependencies"
        } else {
            "dependencies"
        };
        update_package_json_deps(&pkg_path, &installed_versions, section, false)?;
    }
    Ok(())
}

/// Remove pacotes de `node_modules` e de `package.json` (`atom rm <pkg>`).
pub fn cmd_remove(dir: &Path, packages: &[String]) -> Result<(), String> {
    if packages.is_empty() {
        return Err("Uso: atom rm <pacote>".to_string());
    }
    let mut removed = Vec::new();
    for pkg in packages {
        let target = dir.join("node_modules").join(pkg);
        if target.exists() {
            std::fs::remove_dir_all(&target)
                .map_err(|e| format!("Falha ao remover {}: {e}", target.display()))?;
            println!("Removido {pkg}");
        } else {
            println!("Pacote {pkg} nao encontrado em node_modules");
        }
        removed.push((pkg.clone(), String::new()));
    }
    let pkg_path = dir.join("package.json");
    if pkg_path.is_file() {
        update_package_json_deps(&pkg_path, &removed, "dependencies", true)?;
    }
    Ok(())
}

pub fn cmd_build(dir: &Path) -> Result<(), String> {
    let mut sources = Vec::new();
    collect_build_sources(dir, dir, &mut sources)?;
    if sources.is_empty() {
        return Err("Nenhum arquivo JavaScript/TypeScript encontrado para compilar.".to_string());
    }

    let out_dir = dir.join("dist");
    let mut built = 0usize;
    let mut outputs = HashSet::new();
    for source_path in sources {
        let relative = source_path
            .strip_prefix(dir)
            .map_err(|e| format!("Falha ao resolver caminho '{}': {e}", source_path.display()))?;
        let extension = relative
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("");
        let is_typescript = matches!(extension, "ts" | "tsx" | "mts" | "cts");
        let mut output_relative = relative.to_path_buf();
        if is_typescript {
            let output_extension = match extension {
                "mts" => "mjs",
                "cts" => "cjs",
                _ => "js",
            };
            output_relative.set_extension(output_extension);
        }
        if !outputs.insert(output_relative.clone()) {
            return Err(format!(
                "Mais de um arquivo gera a mesma saída: {}",
                output_relative.display()
            ));
        }

        let output_path = out_dir.join(&output_relative);
        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
        }

        if is_typescript {
            let source = std::fs::read_to_string(&source_path)
                .map_err(|e| format!("Falha ao ler '{}': {e}", source_path.display()))?;
            let kind = match detect_module_kind(&source_path, &source) {
                ModuleKind::Esm => SourceKind::Module,
                ModuleKind::CommonJs => SourceKind::Script,
            };
            let language = if extension == "tsx" {
                Language::Tsx
            } else {
                Language::TypeScript
            };
            let map_source_path = source_map_source_path(&output_relative, relative);
            let transpiled = transpile(&source, kind, language, &map_source_path)
                .map_err(|e| format!("Falha ao transpilar '{}': {e}", source_path.display()))?;
            let code = rewrite_ts_import_extensions(&transpiled.code);
            let map_name = output_path
                .file_name()
                .map(|name| format!("{}.map", name.to_string_lossy()))
                .ok_or_else(|| format!("Caminho de saída inválido: {}", output_path.display()))?;
            let mut output = code;
            if !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(&format!("//# sourceMappingURL={map_name}\n"));
            std::fs::write(&output_path, output)
                .map_err(|e| format!("Falha ao gravar '{}': {e}", output_path.display()))?;
            let output_extension = output_relative
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("js");
            std::fs::write(
                output_path.with_extension(format!("{output_extension}.map")),
                transpiled.source_map,
            )
            .map_err(|e| format!("Falha ao gravar mapa de '{}': {e}", output_path.display()))?;
        } else {
            std::fs::copy(&source_path, &output_path).map_err(|e| {
                format!(
                    "Falha ao copiar '{}' para '{}': {e}",
                    source_path.display(),
                    output_path.display()
                )
            })?;
        }
        built += 1;
    }

    println!(
        "Build concluído: {built} arquivo(s) em {}",
        out_dir.display()
    );
    Ok(())
}

fn collect_build_sources(
    root: &Path,
    current: &Path,
    sources: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let mut entries = std::fs::read_dir(current)
        .map_err(|e| format!("Falha ao ler '{}': {e}", current.display()))?
        .map(|entry| entry.map_err(|e| format!("Falha ao listar '{}': {e}", current.display())))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Falha ao consultar '{}': {e}", path.display()))?;
        if file_type.is_dir() {
            let name = entry.file_name();
            if matches!(
                name.to_str(),
                Some("node_modules" | "dist" | "target" | ".git" | ".atom_cache")
            ) {
                continue;
            }
            collect_build_sources(root, &path, sources)?;
        } else if file_type.is_file() {
            let relative = path
                .strip_prefix(root)
                .map_err(|e| format!("Falha ao resolver caminho '{}': {e}", path.display()))?;
            if is_build_source(relative) {
                sources.push(path);
            }
        }
    }
    Ok(())
}

fn is_build_source(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts") {
        return false;
    }
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("ts" | "tsx" | "mts" | "cts" | "js" | "mjs" | "cjs")
    )
}

fn source_map_source_path(output_relative: &Path, source_relative: &Path) -> PathBuf {
    let mut path = PathBuf::from("..");
    if let Some(parent) = output_relative.parent() {
        for _ in parent.components() {
            path.push("..");
        }
    }
    path.push(source_relative);
    path
}

fn rewrite_ts_import_extensions(code: &str) -> String {
    let mut output = String::with_capacity(code.len());
    let mut index = 0;
    while index < code.len() {
        let rest = &code[index..];
        let Some(first) = rest.chars().next() else {
            break;
        };
        if first == '\'' || first == '"' {
            let quote = first;
            let prefix = output.trim_end();
            let is_module_specifier = ends_with_keyword(prefix, "from")
                || ends_with_keyword(prefix, "import")
                || prefix.ends_with("import(")
                || prefix.ends_with("import (")
                || prefix.ends_with("require(")
                || prefix.ends_with("require (");
            let mut end = index + quote.len_utf8();
            let mut escaped = false;
            let mut closed = false;
            while end < code.len() {
                let ch = code[end..].chars().next().unwrap();
                end += ch.len_utf8();
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    closed = true;
                    break;
                }
            }
            if !closed {
                output.push_str(&code[index..]);
                break;
            }
            let content_end = end.saturating_sub(quote.len_utf8());
            let content = &code[index + quote.len_utf8()..content_end];
            let replacement = if is_module_specifier {
                rewrite_ts_specifier(content)
            } else {
                None
            };
            output.push(quote);
            output.push_str(replacement.as_deref().unwrap_or(content));
            output.push(quote);
            index = end;
        } else {
            output.push(first);
            index += first.len_utf8();
        }
    }
    output
}

fn ends_with_keyword(value: &str, keyword: &str) -> bool {
    value
        .strip_suffix(keyword)
        .is_some_and(|prefix| prefix.chars().last().is_none_or(char::is_whitespace))
}

fn rewrite_ts_specifier(specifier: &str) -> Option<String> {
    if !(specifier.starts_with("./") || specifier.starts_with("../")) {
        return None;
    }
    let (from, to) = if specifier.ends_with(".tsx") || specifier.ends_with(".ts") {
        (
            if specifier.ends_with(".tsx") {
                ".tsx"
            } else {
                ".ts"
            },
            ".js",
        )
    } else if specifier.ends_with(".mts") {
        (".mts", ".mjs")
    } else if specifier.ends_with(".cts") {
        (".cts", ".cjs")
    } else {
        return None;
    };
    Some(format!(
        "{}{}",
        &specifier[..specifier.len() - from.len()],
        to
    ))
}

/// Executa um script definido em `"scripts"` do `package.json` (`atom run <script>`).
pub fn cmd_run_script(
    dir: &Path,
    script_name: Option<&str>,
    extra_args: &[String],
) -> Result<i32, String> {
    let pkg_path = dir.join("package.json");
    if !pkg_path.is_file() {
        return Err("package.json nao encontrado no diretorio atual.".to_string());
    }
    let raw = std::fs::read_to_string(&pkg_path)
        .map_err(|e| format!("Falha ao ler package.json: {e}"))?;
    let scripts = extract_object_map(&raw, "scripts");

    let Some(name) = script_name else {
        if scripts.is_empty() {
            println!("Nenhum script definido em package.json.");
        } else {
            println!("Scripts disponiveis em package.json:");
            for (k, v) in &scripts {
                println!("  {k}: {v}");
            }
        }
        return Ok(0);
    };

    let Some(command) = scripts.get(name) else {
        return Err(format!("Script '{name}' nao encontrado em package.json."));
    };

    let full_cmd = if extra_args.is_empty() {
        command.clone()
    } else {
        format!("{command} {}", extra_args.join(" "))
    };
    println!("> {name}: {full_cmd}");

    // Garante que `atom` e `node_modules/.bin` estejam no PATH do subprocesso
    let mut path_entries = Vec::new();
    let nm_bin = dir.join("node_modules").join(".bin");
    if nm_bin.is_dir() {
        path_entries.push(nm_bin.to_string_lossy().to_string());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            path_entries.push(parent.to_string_lossy().to_string());
        }
    }
    if let Some(cur_path) = std::env::var_os("PATH") {
        path_entries.push(cur_path.to_string_lossy().to_string());
    }
    let sep = if cfg!(target_os = "windows") {
        ";"
    } else {
        ":"
    };
    let new_path = path_entries.join(sep);

    let status = if cfg!(target_os = "windows") {
        Command::new("cmd.exe")
            .args(["/C", &full_cmd])
            .current_dir(dir)
            .env("PATH", new_path)
            .status()
    } else {
        Command::new("sh")
            .args(["-c", &full_cmd])
            .current_dir(dir)
            .env("PATH", new_path)
            .status()
    }
    .map_err(|e| format!("Falha ao executar script '{name}': {e}"))?;

    Ok(status.code().unwrap_or(1))
}

fn strip_version_spec(spec: &str) -> String {
    // Suporta `@scope/pkg@1.0.0` e `pkg@1.0.0`
    if let Some(rest) = spec.strip_prefix('@') {
        if let Some(idx) = rest.find('@') {
            return format!("@{}", &rest[..idx]);
        }
        return spec.to_string();
    }
    if let Some(idx) = spec.find('@') {
        return spec[..idx].to_string();
    }
    spec.to_string()
}

fn install_recursive(
    dir: &Path,
    pkg_name: &str,
    visited: &mut HashSet<String>,
) -> Result<String, String> {
    if !visited.insert(pkg_name.to_string()) {
        return Ok(String::new());
    }
    let encoded = pkg_name.replace('/', "%2F");
    let meta_url = format!("https://registry.npmjs.org/{encoded}/latest");
    let curl_bin = if cfg!(target_os = "windows") {
        "curl.exe"
    } else {
        "curl"
    };
    let tar_bin = if cfg!(target_os = "windows") {
        "tar.exe"
    } else {
        "tar"
    };

    let meta_out = Command::new(curl_bin)
        .args(["-fsSL", &meta_url])
        .output()
        .map_err(|e| format!("Falha ao executar {curl_bin}: {e}"))?;
    if !meta_out.status.success() {
        return Err(format!(
            "Pacote '{pkg_name}' nao encontrado no registro npm ({})",
            String::from_utf8_lossy(&meta_out.stderr).trim()
        ));
    }
    let meta_json = String::from_utf8_lossy(&meta_out.stdout).to_string();
    let version = extract_json_string(&meta_json, "version").unwrap_or_else(|| "0.0.0".to_string());
    let tarball_url = extract_json_string(&meta_json, "tarball")
        .ok_or_else(|| format!("Tarball nao encontrado para '{pkg_name}'"))?;

    let target_dir = dir.join("node_modules").join(pkg_name);
    if target_dir.exists() {
        let _ = std::fs::remove_dir_all(&target_dir);
    }
    std::fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Falha ao criar {}: {e}", target_dir.display()))?;

    let tgz_path = std::env::temp_dir().join(format!(
        "atom_pkg_{}_{}.tgz",
        pkg_name.replace(['/', '@'], "_"),
        std::process::id()
    ));
    let dl_status = Command::new(curl_bin)
        .args(["-fsSL", "-o", &tgz_path.to_string_lossy(), &tarball_url])
        .status()
        .map_err(|e| format!("Falha ao baixar {pkg_name}: {e}"))?;
    if !dl_status.success() {
        return Err(format!("Falha ao baixar tarball de '{pkg_name}'"));
    }

    let tar_status = Command::new(tar_bin)
        .args([
            "-xzf",
            &tgz_path.to_string_lossy(),
            "-C",
            &target_dir.to_string_lossy(),
            "--strip-components=1",
        ])
        .status()
        .map_err(|e| format!("Falha ao extrair {pkg_name}: {e}"))?;
    let _ = std::fs::remove_file(&tgz_path);
    if !tar_status.success() {
        return Err(format!("Falha ao extrair tarball de '{pkg_name}'"));
    }

    println!("+ {pkg_name}@{version}");

    let deps = extract_object_map(&meta_json, "dependencies");
    for dep_name in deps.keys() {
        install_recursive(dir, dep_name, visited)?;
    }

    Ok(version)
}

pub fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = json.find(&needle)?;
    let after = &json[idx + needle.len()..];
    let colon = after.find(':')?;
    let rest = after[colon + 1..].trim_start();
    let stripped = rest.strip_prefix('"')?;
    let end = stripped.find('"')?;
    Some(stripped[..end].to_string())
}

pub fn extract_object_map(json: &str, key: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let needle = format!("\"{key}\"");
    let Some(idx) = json.find(&needle) else {
        return map;
    };
    let after = &json[idx + needle.len()..];
    let Some(colon) = after.find(':') else {
        return map;
    };
    let rest = after[colon + 1..].trim_start();
    let Some(open) = rest.strip_prefix('{') else {
        return map;
    };
    let Some(close_idx) = open.find('}') else {
        return map;
    };
    let body = &open[..close_idx];
    let mut pos = 0usize;
    let bytes = body.as_bytes();
    while pos < bytes.len() {
        let Some(k_start) = body[pos..].find('"') else {
            break;
        };
        let k_from = pos + k_start + 1;
        let Some(k_end) = body[k_from..].find('"') else {
            break;
        };
        let k = body[k_from..k_from + k_end].to_string();
        let after_k = &body[k_from + k_end + 1..];
        let Some(col) = after_k.find(':') else {
            break;
        };
        let after_col = &after_k[col + 1..];
        let Some(v_start) = after_col.find('"') else {
            break;
        };
        let v_from = v_start + 1;
        let Some(v_end) = after_col[v_from..].find('"') else {
            break;
        };
        let v = after_col[v_from..v_from + v_end].to_string();
        map.insert(k, v);
        pos = k_from + k_end + 1 + col + 1 + v_from + v_end + 1;
    }
    map
}

fn update_package_json_deps(
    pkg_path: &PathBuf,
    entries: &[(String, String)],
    section: &str,
    remove: bool,
) -> Result<(), String> {
    let mut raw =
        std::fs::read_to_string(pkg_path).map_err(|e| format!("Falha ao ler package.json: {e}"))?;
    if remove {
        raw = update_json_section(&raw, "dependencies", entries, true);
        raw = update_json_section(&raw, "devDependencies", entries, true);
    } else {
        raw = update_json_section(&raw, section, entries, false);
        let other_section = if section == "devDependencies" {
            "dependencies"
        } else {
            "devDependencies"
        };
        raw = update_json_section(&raw, other_section, entries, true);
    }

    std::fs::write(pkg_path, raw).map_err(|e| format!("Falha ao gravar package.json: {e}"))
}

fn update_json_section(
    raw: &str,
    section: &str,
    entries: &[(String, String)],
    remove: bool,
) -> String {
    let mut deps = extract_object_map(raw, section);
    for (name, ver) in entries {
        if remove {
            deps.remove(name);
        } else if !ver.is_empty() {
            deps.insert(name.clone(), format!("^{ver}"));
        }
    }

    let deps_body = if deps.is_empty() {
        "{}".to_string()
    } else {
        let lines: Vec<String> = deps
            .iter()
            .map(|(k, v)| format!("    {k:?}: {v:?}"))
            .collect();
        format!("{{\n{}\n  }}", lines.join(",\n"))
    };

    if let Some(idx) = raw.find(&format!("\"{section}\"")) {
        let before = &raw[..idx];
        let after = &raw[idx..];
        if let Some(open) = after.find('{') {
            if let Some(close) = after[open..].find('}') {
                return format!(
                    "{before}\"{section}\": {deps_body}{}",
                    &after[open + close + 1..]
                );
            } else {
                return raw.to_string();
            }
        } else {
            return raw.to_string();
        }
    }

    if remove || deps.is_empty() {
        return raw.to_string();
    }
    if let Some(last_brace) = raw.rfind('}') {
        let before = raw[..last_brace].trim_end();
        let comma = if before.ends_with('{') || before.ends_with(',') {
            ""
        } else {
            ","
        };
        format!("{before}{comma}\n  \"{section}\": {deps_body}\n}}\n")
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{cmd_build, extract_object_map, update_package_json_deps};
    use std::path::PathBuf;

    fn test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("atom_cli_{name}_{}", std::process::id()))
    }

    #[test]
    fn build_transpiles_project_files_to_dist() {
        let dir = test_dir("build");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/index.ts"),
            "import { value } from \"./value.ts\";\nexport const result: number = value;\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/value.ts"),
            "export const value: number = 42;\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/native.js"), "module.exports = 7;\n").unwrap();
        std::fs::write(
            dir.join("src/types.d.ts"),
            "declare const ignored: string;\n",
        )
        .unwrap();

        cmd_build(&dir).unwrap();

        let output = std::fs::read_to_string(dir.join("dist/src/index.js")).unwrap();
        assert!(output.contains("from \"./value.js\""));
        assert!(output.contains("sourceMappingURL=index.js.map"));
        assert!(dir.join("dist/src/index.js.map").is_file());
        assert!(dir.join("dist/src/native.js").is_file());
        assert!(!dir.join("dist/src/types.d.js").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_updates_dev_dependencies_and_remove_clears_both_sections() {
        let dir = test_dir("package_json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let package_json = dir.join("package.json");
        std::fs::write(
            &package_json,
            "{\n  \"dependencies\": {\"runtime\": \"^1.0.0\"}\n}\n",
        )
        .unwrap();

        update_package_json_deps(
            &package_json,
            &[("vite".into(), "6.0.0".into())],
            "devDependencies",
            false,
        )
        .unwrap();
        let raw = std::fs::read_to_string(&package_json).unwrap();
        assert_eq!(
            extract_object_map(&raw, "devDependencies").get("vite"),
            Some(&"^6.0.0".to_string())
        );

        update_package_json_deps(
            &package_json,
            &[
                ("runtime".into(), String::new()),
                ("vite".into(), String::new()),
            ],
            "dependencies",
            true,
        )
        .unwrap();
        let raw = std::fs::read_to_string(&package_json).unwrap();
        assert!(extract_object_map(&raw, "dependencies").is_empty());
        assert!(extract_object_map(&raw, "devDependencies").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
