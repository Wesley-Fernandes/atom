use std::collections::HashMap;
use std::path::{Path, PathBuf};

use atom_vm::{PropertyDescriptor, PropertyKey, Value, VmContext, VmError};

/// Ordem de extensões da RT-08 (`.d.ts` nunca é executado).
pub const ENTRY_EXTENSIONS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

/// Verifica se um caminho termina com `.d.ts` (ou `.d.mts`/`.d.cts`).
pub fn is_declaration_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts")
}

/// Normaliza separadores e caminhos Windows (incluindo letra de unidade `C:\...`).
pub fn normalize_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Resolve um especificador de módulo a partir de `base_dir` seguindo RT-04/RT-05/RT-08.
pub fn resolve_module_path(specifier: &str, base_dir: &Path) -> Result<PathBuf, VmError> {
    let clean = specifier.replace('/', std::path::MAIN_SEPARATOR_STR);
    let candidate = if Path::new(&clean).is_absolute() || clean.starts_with('.') {
        base_dir.join(&clean)
    } else {
        // Procura em `node_modules` subindo a árvore de diretórios
        if let Some(found) = resolve_node_modules(specifier, base_dir) {
            return Ok(found);
        }
        base_dir.join(&clean)
    };

    if candidate.is_file() && !is_declaration_file(&candidate) {
        return Ok(normalize_path(&candidate));
    }

    // Tenta adicionar extensões na ordem RT-08
    if candidate.extension().is_none() || is_declaration_file(&candidate) {
        for ext in ENTRY_EXTENSIONS {
            let with_ext = PathBuf::from(format!("{}.{ext}", candidate.display()));
            if with_ext.is_file() && !is_declaration_file(&with_ext) {
                return Ok(normalize_path(&with_ext));
            }
        }
    }

    // Tenta pasta `index/`
    if candidate.is_dir() {
        for ext in ENTRY_EXTENSIONS {
            let idx = candidate.join(format!("index.{ext}"));
            if idx.is_file() && !is_declaration_file(&idx) {
                return Ok(normalize_path(&idx));
            }
        }
    }

    Err(VmError::Runtime(format!(
        "Cannot find module '{specifier}' from '{}'",
        base_dir.display()
    )))
}

fn resolve_node_modules(specifier: &str, start_dir: &Path) -> Option<PathBuf> {
    let mut dir = Some(start_dir);
    while let Some(cur) = dir {
        let nm = cur.join("node_modules").join(specifier);
        if nm.is_file() && !is_declaration_file(&nm) {
            return Some(normalize_path(&nm));
        }
        if nm.is_dir() {
            let pkg = nm.join("package.json");
            if let Ok(raw) = std::fs::read_to_string(&pkg) {
                if let Some(main_field) = extract_package_main(&raw) {
                    let target = nm.join(main_field);
                    if target.is_file() {
                        return Some(normalize_path(&target));
                    }
                }
            }
            for ext in ["mjs", "cjs", "js", "ts"] {
                let idx = nm.join(format!("index.{ext}"));
                if idx.is_file() {
                    return Some(normalize_path(&idx));
                }
            }
        }
        for ext in ["mjs", "cjs", "js", "ts"] {
            let f = PathBuf::from(format!("{}.{ext}", nm.display()));
            if f.is_file() {
                return Some(normalize_path(&f));
            }
        }
        dir = cur.parent();
    }
    None
}

fn extract_package_main(json_text: &str) -> Option<String> {
    for key in ["\"module\"", "\"main\""] {
        if let Some(idx) = json_text.find(key) {
            let after = &json_text[idx + key.len()..];
            if let Some(colon) = after.find(':') {
                let rest = after[colon + 1..].trim_start();
                if let Some(stripped) = rest.strip_prefix('"') {
                    if let Some(end) = stripped.find('"') {
                        return Some(stripped[..end].to_string());
                    }
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    Esm,
    CommonJs,
}

pub fn detect_module_kind(path: &Path, source: &str) -> ModuleKind {
    match path.extension().and_then(|e| e.to_str()) {
        Some("mjs" | "mts") => ModuleKind::Esm,
        Some("cjs" | "cts") => ModuleKind::CommonJs,
        _ => {
            if source.contains("import ") || source.contains("export ") {
                ModuleKind::Esm
            } else {
                ModuleKind::CommonJs
            }
        }
    }
}

/// Loader de módulos ESM e CommonJS com cache por caminho canônico.
pub struct ModuleLoader {
    pub cjs_cache: HashMap<PathBuf, Value>,
    pub esm_cache: HashMap<PathBuf, Value>,
    pub loaded_files: Vec<PathBuf>,
}

impl ModuleLoader {
    pub fn new() -> Self {
        Self {
            cjs_cache: HashMap::new(),
            esm_cache: HashMap::new(),
            loaded_files: Vec::new(),
        }
    }

    pub fn load_file(&mut self, ctx: &mut VmContext, path: &Path) -> Result<Value, VmError> {
        let canon = normalize_path(path);
        if is_declaration_file(&canon) {
            return Err(VmError::Syntax(format!(
                "Cannot execute TypeScript declaration file: {}",
                canon.display()
            )));
        }
        if !self.loaded_files.contains(&canon) {
            self.loaded_files.push(canon.clone());
        }
        let raw = std::fs::read_to_string(&canon)
            .map_err(|e| VmError::Runtime(format!("Failed to read '{}': {e}", canon.display())))?;

        let ext = canon.extension().and_then(|e| e.to_str()).unwrap_or("");
        let is_ts = matches!(ext, "ts" | "tsx" | "mts" | "cts");
        let is_tsx = ext == "tsx";
        let kind = detect_module_kind(&canon, &raw);

        let js_code = if is_ts {
            ctx.transpile_ts(&raw, kind == ModuleKind::Esm, is_tsx, &canon)?
        } else {
            raw
        };

        match kind {
            ModuleKind::Esm => self.exec_esm(ctx, &canon, &js_code),
            ModuleKind::CommonJs => self.exec_cjs(ctx, &canon, &js_code),
        }
    }

    pub fn exec_esm(
        &mut self,
        ctx: &mut VmContext,
        path: &Path,
        js_code: &str,
    ) -> Result<Value, VmError> {
        if let Some(&cached) = self.esm_cache.get(path) {
            return Ok(cached);
        }
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let rewritten = self.inline_relative_imports(ctx, js_code, base_dir)?;
        let ns = ctx.eval_module(&rewritten)?;
        let _pin = ctx.pin(ns);
        std::mem::forget(_pin);
        self.esm_cache.insert(path.to_path_buf(), ns);
        Ok(ns)
    }

    /// Resolve `import ... from '...'` relativos carregando as dependências no loader.
    fn inline_relative_imports(
        &mut self,
        ctx: &mut VmContext,
        code: &str,
        base_dir: &Path,
    ) -> Result<String, VmError> {
        let mut out = String::new();
        for line in code.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("import ") && trimmed.contains(" from ") {
                if let Some((lhs, spec)) = parse_import_line(trimmed) {
                    let target = resolve_module_path(&spec, base_dir)?;
                    let ns = self.load_file(ctx, &target)?;
                    let key_name = format!("__atom_mod_{}", self.loaded_files.len());
                    ctx.set_global(&key_name, ns)?;
                    if let Some(binding) = lhs.strip_prefix("* as ") {
                        out.push_str(&format!(
                            "const {} = globalThis.{key_name};\n",
                            binding.trim()
                        ));
                    } else if lhs.starts_with('{') && lhs.ends_with('}') {
                        out.push_str(&format!("const {lhs} = globalThis.{key_name};\n"));
                    } else {
                        out.push_str(&format!(
                            "const {lhs} = globalThis.{key_name}.default ?? globalThis.{key_name};\n"
                        ));
                    }
                    continue;
                }
            }
            out.push_str(line);
            out.push('\n');
        }
        Ok(out)
    }

    pub fn exec_cjs(
        &mut self,
        ctx: &mut VmContext,
        path: &Path,
        js_code: &str,
    ) -> Result<Value, VmError> {
        if let Some(&cached) = self.cjs_cache.get(path) {
            return Ok(cached);
        }
        let obj_proto = ctx.host().intrinsics().object_proto;
        let module_obj = ctx.host_mut().alloc_object(obj_proto)?;
        let _mg = ctx.pin(module_obj);
        let exports_obj = ctx.host_mut().alloc_object(obj_proto)?;
        let _eg = ctx.pin(exports_obj);
        ctx.host_mut().define_own_property(
            module_obj,
            &PropertyKey::from_utf8("exports"),
            PropertyDescriptor {
                value: Some(exports_obj),
                writable: Some(true),
                enumerable: Some(true),
                configurable: Some(true),
                ..Default::default()
            },
        )?;
        self.cjs_cache.insert(path.to_path_buf(), exports_obj);

        let dir_str = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .replace('\\', "\\\\");
        let file_str = path.to_string_lossy().replace('\\', "\\\\");

        // Instala wrapper temporário com __filename / __dirname / module / exports / require
        let prev_mod = ctx
            .get_global("__atom_cjs_module")
            .unwrap_or(Value::UNDEFINED);
        let prev_exp = ctx
            .get_global("__atom_cjs_exports")
            .unwrap_or(Value::UNDEFINED);
        ctx.set_global("__atom_cjs_module", module_obj)?;
        ctx.set_global("__atom_cjs_exports", exports_obj)?;

        let wrapped = format!(
            "(function(exports, module, __filename, __dirname) {{\n{js_code}\n}})(globalThis.__atom_cjs_exports, globalThis.__atom_cjs_module, \"{file_str}\", \"{dir_str}\");"
        );
        ctx.eval_script(&wrapped)?;

        let final_exports = ctx
            .host_mut()
            .get_property(module_obj, &PropertyKey::from_utf8("exports"))?;
        let _fg = ctx.pin(final_exports);
        std::mem::forget(_fg);
        self.cjs_cache.insert(path.to_path_buf(), final_exports);

        ctx.set_global("__atom_cjs_module", prev_mod)?;
        ctx.set_global("__atom_cjs_exports", prev_exp)?;
        Ok(final_exports)
    }
}

impl Default for ModuleLoader {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_import_line(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("import ")?;
    let (lhs, rhs) = rest.split_once(" from ")?;
    let spec = rhs.trim().trim_end_matches(';').trim();
    let spec = spec
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| spec.strip_prefix('"').and_then(|s| s.strip_suffix('"')))?;
    Some((lhs.trim().to_string(), spec.to_string()))
}
