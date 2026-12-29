//! `atom app --terminal <dir>`: empacota um diretorio ja buildado (ex.: `dist/`)
//! em um executavel console autocontido.
//!
//! O executavel e uma copia do proprio `atom.exe` com um pacote anexado no fim:
//! `[exe][payload][footer: MAGIC "ATOMAPP" + offset + tamanho]`. Ao abrir, o
//! runtime le o footer, extrai o pacote para o cache local e roda o entrypoint
//! como `node index.js` (mesmo event loop, `require`, `fs`, etc.).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use atom_runtime::AtomRuntime;

const PAYLOAD_MAGIC: &[u8; 8] = b"ATOMAPP1";
const FOOTER_MAGIC: &[u8; 8] = b"ATOMAPP!";
const FOOTER_LEN: u64 = 24;
const PAYLOAD_VERSION: u32 = 1;
const FLAG_TERMINAL: u32 = 1;

fn fnv1a64(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn json_string_field(raw: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = raw.find(&needle)?;
    let rest = raw[idx + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == '-').to_string();
    if cleaned.is_empty() {
        "app".to_string()
    } else {
        cleaned
    }
}

fn app_name(project_root: &Path, input_dir: &Path) -> String {
    let read_name = |dir: &Path| -> Option<String> {
        let raw = fs::read_to_string(dir.join("package.json")).ok()?;
        json_string_field(&raw, "name")
    };
    if let Some(name) = read_name(input_dir) {
        return sanitize_name(&name);
    }
    if let Some(name) = read_name(project_root) {
        return sanitize_name(&name);
    }
    input_dir
        .file_name()
        .map(|n| sanitize_name(&n.to_string_lossy()))
        .unwrap_or_else(|| "app".to_string())
}

fn find_entry(dir: &Path, project_root: &Path, explicit: Option<&str>) -> Result<String, String> {
    let exists = |rel: &str| -> bool {
        let p = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        p.is_file()
    };
    if let Some(entry) = explicit {
        let rel = entry
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_string();
        if !exists(&rel) {
            return Err(format!(
                "Arquivo de entrada '{entry}' nao existe em {}",
                dir.display()
            ));
        }
        return Ok(rel);
    }
    // package.json dentro do proprio diretorio buildado
    if let Ok(raw) = fs::read_to_string(dir.join("package.json")) {
        for key in ["main", "module"] {
            if let Some(main) = json_string_field(&raw, key) {
                let rel = main.replace('\\', "/").trim_start_matches("./").to_string();
                if exists(&rel) {
                    return Ok(rel);
                }
            }
        }
    }
    for candidate in ["index.js", "index.mjs", "index.cjs", "main.js", "server.js"] {
        if exists(candidate) {
            return Ok(candidate.to_string());
        }
    }
    // package.json do projeto (ex.: main/module "src/index.ts" -> dist/src/index.js)
    if let Ok(raw) = fs::read_to_string(project_root.join("package.json")) {
        for key in ["main", "module"] {
            let Some(main) = json_string_field(&raw, key) else {
                continue;
            };
            let mapped = main.replace('\\', "/").trim_start_matches("./").to_string();
            let mapped = if let Some(stem) = mapped
                .strip_suffix(".ts")
                .or_else(|| mapped.strip_suffix(".tsx"))
                .or_else(|| mapped.strip_suffix(".mts"))
            {
                if mapped.ends_with(".mts") {
                    format!("{stem}.mjs")
                } else {
                    format!("{stem}.js")
                }
            } else if let Some(stem) = mapped.strip_suffix(".cts") {
                format!("{stem}.cjs")
            } else {
                mapped
            };
            if exists(&mapped) {
                return Ok(mapped);
            }
        }
    }
    Err(format!(
        "Nao foi possivel encontrar o arquivo de entrada em {}. Use --entry <arquivo> (relativo ao diretorio).",
        dir.display()
    ))
}

fn collect_files(
    root: &Path,
    current: &Path,
    prefix: &str,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut entries = fs::read_dir(current)
        .map_err(|e| format!("Falha ao ler '{}': {e}", current.display()))?
        .map(|e| e.map_err(|e| format!("Falha ao listar '{}': {e}", current.display())))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Falha ao consultar '{}': {e}", path.display()))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if file_type.is_dir() {
            if matches!(name.as_str(), ".git" | "target" | ".atom_cache") {
                continue;
            }
            let _ = root;
            collect_files(root, &path, &rel, files)?;
        } else if file_type.is_file() {
            let data =
                fs::read(&path).map_err(|e| format!("Falha ao ler '{}': {e}", path.display()))?;
            files.push((rel, data));
        }
    }
    Ok(())
}

/// Gera o executavel console a partir do diretorio buildado (`dist/`).
pub fn cmd_app(
    cwd: &Path,
    input: &Path,
    out: Option<&Path>,
    entry: Option<&str>,
    terminal: bool,
) -> Result<(), String> {
    let input_dir = fs::canonicalize(input)
        .map_err(|e| format!("Diretorio '{}' invalido: {e}", input.display()))?;
    if !input_dir.is_dir() {
        return Err(format!("'{}' nao e um diretorio", input.display()));
    }
    let project_root = input_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| input_dir.clone());

    let entry_rel = find_entry(&input_dir, &project_root, entry)?;
    let name = app_name(&project_root, &input_dir);

    let out_path = match out {
        Some(p) => {
            let p = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            if p.is_dir() {
                p.join(format!("{name}.exe"))
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                p
            } else {
                p.with_extension("exe")
            }
        }
        None => cwd.join(format!("{name}.exe")),
    };

    // Coleta os arquivos do diretorio buildado
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_files(&input_dir, &input_dir, "", &mut files)?;
    if !input_dir.join("node_modules").is_dir() {
        let parent_nm = project_root.join("node_modules");
        if parent_nm.is_dir() {
            collect_files(&project_root, &parent_nm, "node_modules", &mut files)?;
        }
    }
    if files.is_empty() {
        return Err(format!(
            "Nenhum arquivo encontrado em {}",
            input_dir.display()
        ));
    }

    // Hash do conteudo para diferenciar versoes no cache de extracao
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a64(hash, entry_rel.as_bytes());
    for (path, data) in &files {
        hash = fnv1a64(hash, path.as_bytes());
        hash = fnv1a64(hash, data);
    }

    // Monta o payload
    let flags = if terminal { FLAG_TERMINAL } else { 0 };
    let mut payload: Vec<u8> = Vec::new();
    payload.extend_from_slice(PAYLOAD_MAGIC);
    payload.extend_from_slice(&PAYLOAD_VERSION.to_le_bytes());
    payload.extend_from_slice(&flags.to_le_bytes());
    payload.extend_from_slice(&hash.to_le_bytes());
    payload.extend_from_slice(&(entry_rel.len() as u32).to_le_bytes());
    payload.extend_from_slice(entry_rel.as_bytes());
    payload.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (path, data) in &files {
        payload.extend_from_slice(&(path.len() as u32).to_le_bytes());
        payload.extend_from_slice(&(data.len() as u64).to_le_bytes());
        payload.extend_from_slice(path.as_bytes());
        payload.extend_from_slice(data);
    }

    // Copia o proprio atom.exe e anexa payload + footer
    let exe_src = std::env::current_exe()
        .and_then(|p| fs::canonicalize(p))
        .map_err(|e| format!("Falha ao localizar o executavel do atom: {e}"))?;
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
        }
    }
    if let Ok(existing) = fs::canonicalize(&out_path) {
        if existing == exe_src {
            return Err("O executavel de saida nao pode ser o proprio atom.exe".to_string());
        }
    }
    fs::copy(&exe_src, &out_path).map_err(|e| {
        format!(
            "Falha ao copiar atom.exe para '{}': {e}",
            out_path.display()
        )
    })?;
    let exe_size = fs::metadata(&out_path)
        .map_err(|e| format!("Falha ao consultar '{}': {e}", out_path.display()))?
        .len();

    let mut f = OpenOptions::new()
        .append(true)
        .open(&out_path)
        .map_err(|e| format!("Falha ao abrir '{}': {e}", out_path.display()))?;
    f.write_all(&payload)
        .map_err(|e| format!("Falha ao gravar payload: {e}"))?;
    f.write_all(FOOTER_MAGIC)
        .map_err(|e| format!("Falha ao gravar footer: {e}"))?;
    f.write_all(&exe_size.to_le_bytes())
        .map_err(|e| format!("Falha ao gravar footer: {e}"))?;
    f.write_all(&(payload.len() as u64).to_le_bytes())
        .map_err(|e| format!("Falha ao gravar footer: {e}"))?;
    f.flush()
        .map_err(|e| format!("Falha ao finalizar '{}': {e}", out_path.display()))?;

    let size_mb = (exe_size + payload.len() as u64 + FOOTER_LEN) as f64 / (1024.0 * 1024.0);
    println!(
        "App empacotado: {} ({:.2} MB, {} arquivo(s), entrada {}, modo {})",
        out_path.display(),
        size_mb,
        files.len(),
        entry_rel,
        if terminal {
            "terminal"
        } else {
            "terminal (padrao)"
        }
    );
    Ok(())
}

fn read_u32<R: Read>(r: &mut R) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64<R: Read>(r: &mut R) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_path<R: Read>(r: &mut R, len: u32) -> io::Result<String> {
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn safe_relative_path(rel: &str) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for part in rel.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') || part.contains('\\') {
            return Err(format!("Caminho invalido no pacote: {rel}"));
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() || out.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(format!("Caminho invalido no pacote: {rel}"));
    }
    Ok(out)
}

fn cache_root() -> PathBuf {
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(base).join("atom").join("apps")
    } else {
        std::env::temp_dir().join("atom-apps")
    }
}

fn run_embedded_app<R: Read>(r: &mut R, payload_len: u64) -> Result<i32, String> {
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)
        .map_err(|e| format!("Pacote corrompido: {e}"))?;
    if &magic != PAYLOAD_MAGIC {
        return Err("Pacote invalido (assinatura desconhecida)".to_string());
    }
    let version = read_u32(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
    if version != PAYLOAD_VERSION {
        return Err(format!("Versao de pacote nao suportada: {version}"));
    }
    let _flags = read_u32(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
    let hash = read_u64(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
    let entry_len = read_u32(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
    let entry = read_path(r, entry_len).map_err(|e| format!("Pacote corrompido: {e}"))?;
    let entry_rel = safe_relative_path(&entry)?;
    let count = read_u32(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
    let _ = payload_len;

    let dir = cache_root().join(format!("{hash:016x}"));
    let marker = dir.join(".atom-app");
    let entry_path = dir.join(&entry_rel);

    if !(marker.is_file() && entry_path.is_file()) {
        fs::create_dir_all(&dir)
            .map_err(|e| format!("Falha ao criar cache '{}': {e}", dir.display()))?;
        let mut total_read: u64 = 0;
        for _ in 0..count {
            let path_len = read_u32(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
            let data_len = read_u64(r).map_err(|e| format!("Pacote corrompido: {e}"))?;
            let rel = read_path(r, path_len).map_err(|e| format!("Pacote corrompido: {e}"))?;
            let out_rel = safe_relative_path(&rel)?;
            let out_path = dir.join(&out_rel);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
            }
            let mut out_file = File::create(&out_path)
                .map_err(|e| format!("Falha ao extrair '{}': {e}", out_path.display()))?;
            io::copy(&mut r.by_ref().take(data_len), &mut out_file)
                .map_err(|e| format!("Falha ao extrair '{}': {e}", out_path.display()))?;
            total_read += data_len;
            let _ = total_read;
        }
        fs::write(&marker, b"ok").map_err(|e| format!("Falha ao gravar marcador: {e}"))?;
    }

    let entry_str = entry_path.to_string_lossy().to_string();
    let cache_dir = Some(dir.join(".atom_cache"));
    let mut rt = AtomRuntime::new(cache_dir).map_err(|e| format!("runtime: {e}"))?;
    atom_node::install_node_compat(&mut rt.ctx).map_err(|e| format!("node_compat: {e}"))?;
    // Igual ao `node app.js`: argv[0] = executavel, argv[1] = entrypoint, argv[2..] = args
    let _ = rt
        .ctx
        .eval_script(&format!("process.argv.splice(1, 0, {entry_str:?});"));
    match rt.run_entry(&entry_str, &dir) {
        Ok(_) => Ok(0),
        Err(err) => {
            eprintln!("Uncaught {err}");
            Ok(1)
        }
    }
}

/// Se este executavel tiver um app empacotado, extrai e executa. Retorna o
/// codigo de saida do app; `None` quando e o `atom` normal.
pub fn try_run_embedded() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    let mut f = File::open(&exe).ok()?;
    let size = f.metadata().ok()?.len();
    if size < FOOTER_LEN + 24 {
        return None;
    }
    f.seek(SeekFrom::End(-(FOOTER_LEN as i64))).ok()?;
    let mut footer = [0u8; FOOTER_LEN as usize];
    f.read_exact(&mut footer).ok()?;
    if &footer[..8] != FOOTER_MAGIC {
        return None;
    }
    let offset = u64::from_le_bytes(footer[8..16].try_into().ok()?);
    let payload_len = u64::from_le_bytes(footer[16..24].try_into().ok()?);
    if offset.checked_add(payload_len)?.checked_add(FOOTER_LEN)? != size {
        return None;
    }
    f.seek(SeekFrom::Start(offset)).ok()?;
    match run_embedded_app(&mut f, payload_len) {
        Ok(code) => Some(code),
        Err(err) => {
            eprintln!("atom app: {err}");
            Some(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_and_finds_entry() {
        assert_eq!(sanitize_name("Minha API!"), "Minha-API");
        assert_eq!(sanitize_name("..."), "app");
        let dir = std::env::temp_dir().join(format!("atom_app_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.js"), "console.log(1)").unwrap();
        let entry = find_entry(&dir, &dir, None).unwrap();
        assert_eq!(entry, "index.js");
        assert!(find_entry(&dir, &dir, Some("nao-existe.js")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_unsafe_paths() {
        assert!(safe_relative_path("../evil.js").is_err());
        assert!(safe_relative_path("a/../../evil.js").is_err());
        assert!(safe_relative_path("C:/evil.js").is_err());
        assert!(safe_relative_path("src/index.js").is_ok());
    }
}
