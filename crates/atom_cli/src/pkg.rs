use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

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
pub fn cmd_install(dir: &Path, packages: &[String]) -> Result<(), String> {
    let mut visited = HashSet::new();
    let pkg_path = dir.join("package.json");

    if packages.is_empty() {
        if !pkg_path.is_file() {
            return Err("Nenhum pacote especificado e package.json nao encontrado.".to_string());
        }
        let raw = std::fs::read_to_string(&pkg_path)
            .map_err(|e| format!("Falha ao ler package.json: {e}"))?;
        let deps = extract_object_map(&raw, "dependencies");
        if deps.is_empty() {
            println!("Nenhuma dependencia em package.json.");
            return Ok(());
        }
        for name in deps.keys() {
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
        update_package_json_deps(&pkg_path, &installed_versions, false)?;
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
        update_package_json_deps(&pkg_path, &removed, true)?;
    }
    Ok(())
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
    remove: bool,
) -> Result<(), String> {
    let raw =
        std::fs::read_to_string(pkg_path).map_err(|e| format!("Falha ao ler package.json: {e}"))?;
    let mut deps = extract_object_map(&raw, "dependencies");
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

    let updated = if let Some(idx) = raw.find("\"dependencies\"") {
        let before = &raw[..idx];
        let after = &raw[idx..];
        if let Some(open) = after.find('{') {
            if let Some(close) = after[open..].find('}') {
                format!(
                    "{before}\"dependencies\": {deps_body}{}",
                    &after[open + close + 1..]
                )
            } else {
                raw
            }
        } else {
            raw
        }
    } else if let Some(last_brace) = raw.rfind('}') {
        let before = raw[..last_brace].trim_end();
        let comma = if before.ends_with('{') || before.ends_with(',') {
            ""
        } else {
            ","
        };
        format!("{before}{comma}\n  \"dependencies\": {deps_body}\n}}\n")
    } else {
        raw
    };

    std::fs::write(pkg_path, updated).map_err(|e| format!("Falha ao gravar package.json: {e}"))
}
