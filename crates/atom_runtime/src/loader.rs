use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use atom_vm::{
    BuiltinHost, HostError, PropertyDescriptor, PropertyKey, RootGuard, Value, VmContext, VmError,
};

thread_local! {
    static CJS_DIR_STACK: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static CJS_CACHE_TL: RefCell<HashMap<PathBuf, Value>> = RefCell::new(HashMap::new());
}

/// Instala `globalThis.__atom_require` e fallback `globalThis.require` para resolução CommonJS/npm.
pub fn install_cjs_require(ctx: &mut VmContext) -> Result<(), VmError> {
    CJS_DIR_STACK.with(|s| s.borrow_mut().clear());
    CJS_CACHE_TL.with(|c| c.borrow_mut().clear());
    ctx.register_global_fn("__atom_require", 1, js_atom_require)?;
    ctx.register_global_fn("__atom_require_from", 2, js_atom_require_from)?;
    ctx.eval_script(
        r#"
        globalThis.__atom_cjs_cache = globalThis.__atom_cjs_cache || {};
        if (typeof globalThis.require !== "function") {
            globalThis.require = function require(id) {
                return globalThis.__atom_require(String(id));
            };
        }
        "#,
    )?;
    Ok(())
}

fn js_atom_require(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let base_dir = CJS_DIR_STACK
        .with(|s| s.borrow().last().cloned())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    require_commonjs_from(host, val, &base_dir)
}

fn js_atom_require_from(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let base_value = args.first().copied().unwrap_or(Value::UNDEFINED);
    let specifier_value = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let base_string = host.to_string(base_value)?;
    let base_units = host
        .string_units(base_string)
        .ok_or_else(|| HostError::TypeError("require base path must be a string".into()))?;
    let base_dir = PathBuf::from(String::from_utf16_lossy(&base_units));
    require_commonjs_from(host, specifier_value, &base_dir)
}

fn require_commonjs_from(
    host: &mut dyn BuiltinHost,
    specifier_value: Value,
    base_dir: &Path,
) -> Result<Value, HostError> {
    let str_val = host.to_string(specifier_value)?;
    let units = host
        .string_units(str_val)
        .ok_or_else(|| HostError::TypeError("require(id) expects a string".into()))?;
    let specifier = String::from_utf16_lossy(&units);

    let builtin_name = specifier
        .strip_prefix("node:")
        .or_else(|| specifier.strip_prefix("atom:"))
        .unwrap_or(&specifier);
    let global = host.global_object();
    let node_modules = host.get_property(global, &PropertyKey::from_utf8("__nodeModules"))?;
    if host.is_object(node_modules) {
        let builtin = host.get_property(node_modules, &PropertyKey::from_utf8(builtin_name))?;
        if !builtin.is_undefined() {
            return Ok(builtin);
        }
    }

    let canon = resolve_commonjs_module_path(&specifier, base_dir)
        .map_err(|e| HostError::Error(e.to_string()))?;

    if let Some(cached) = CJS_CACHE_TL.with(|c| c.borrow().get(&canon).copied()) {
        return Ok(cached);
    }

    let raw = std::fs::read_to_string(&canon)
        .map_err(|e| HostError::Error(format!("Failed to read '{}': {e}", canon.display())))?;

    if canon.extension().and_then(|e| e.to_str()) == Some("json") {
        let script = format!("globalThis.__atom_json_tmp = JSON.parse({raw:?});");
        host.eval_script(&script)?;
        let global = host.global_object();
        let tmp_key = PropertyKey::from_utf8("__atom_json_tmp");
        let parsed = host.get_property(global, &tmp_key)?;
        let _ = host.set_property(global, &tmp_key, Value::UNDEFINED);
        cache_cjs_export(host, &canon, parsed)?;
        return Ok(parsed);
    }

    exec_cjs_from_host(host, &canon, &raw)
}

fn cache_cjs_export(
    host: &mut dyn BuiltinHost,
    path: &Path,
    value: Value,
) -> Result<(), HostError> {
    let value_guard = host.roots().pin(value);
    CJS_CACHE_TL.with(|c| c.borrow_mut().insert(path.to_path_buf(), value));
    let global = host.global_object();
    let cache_key = PropertyKey::from_utf8("__atom_cjs_cache");
    if let Ok(cache_obj) = host.get_property(global, &cache_key) {
        let cache_guard = host.roots().pin(cache_obj);
        if host.is_object(cache_obj) {
            let key = PropertyKey::from_utf8(&path.to_string_lossy());
            let _ = host.set_property(cache_obj, &key, value);
        }
        drop(cache_guard);
    }
    drop(value_guard);
    Ok(())
}

struct CjsFrame {
    prev_mod: Value,
    prev_exp: Value,
    module_obj: Value,
    wrapped: String,
    _module_guard: RootGuard,
    _exports_guard: RootGuard,
}

fn prepare_cjs_frame(
    host: &mut dyn BuiltinHost,
    path: &Path,
    js_code: &str,
) -> Result<CjsFrame, HostError> {
    let obj_proto = host.intrinsics().object_proto;
    let module_obj = host.alloc_object(obj_proto)?;
    let module_guard = host.roots().pin(module_obj);
    let exports_obj = host.alloc_object(obj_proto)?;
    let exports_guard = host.roots().pin(exports_obj);
    host.define_own_property(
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
    cache_cjs_export(host, path, exports_obj)?;

    let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let dir_str = parent_dir.to_string_lossy().replace('\\', "\\\\");
    let file_str = path.to_string_lossy().replace('\\', "\\\\");

    let global = host.global_object();
    let mod_key = PropertyKey::from_utf8("__atom_cjs_module");
    let exp_key = PropertyKey::from_utf8("__atom_cjs_exports");
    let prev_mod = host
        .get_property(global, &mod_key)
        .unwrap_or(Value::UNDEFINED);
    let prev_exp = host
        .get_property(global, &exp_key)
        .unwrap_or(Value::UNDEFINED);
    host.set_property(global, &mod_key, module_obj)?;
    host.set_property(global, &exp_key, exports_obj)?;

    CJS_DIR_STACK.with(|s| s.borrow_mut().push(parent_dir.to_path_buf()));

    let wrapped = format!(
        "(function(exports, require, module, __filename, __dirname) {{\n{js_code}\n}})(globalThis.__atom_cjs_exports, function require(id) {{ return globalThis.__atom_require_from(\"{dir_str}\", String(id)); }}, globalThis.__atom_cjs_module, \"{file_str}\", \"{dir_str}\");"
    );
    Ok(CjsFrame {
        prev_mod,
        prev_exp,
        module_obj,
        wrapped,
        _module_guard: module_guard,
        _exports_guard: exports_guard,
    })
}

fn finish_cjs_frame(
    host: &mut dyn BuiltinHost,
    path: &Path,
    frame: CjsFrame,
    eval_ok: bool,
) -> Result<Value, HostError> {
    CJS_DIR_STACK.with(|s| {
        s.borrow_mut().pop();
    });
    let global = host.global_object();
    let _ = host.set_property(
        global,
        &PropertyKey::from_utf8("__atom_cjs_module"),
        frame.prev_mod,
    );
    let _ = host.set_property(
        global,
        &PropertyKey::from_utf8("__atom_cjs_exports"),
        frame.prev_exp,
    );
    if !eval_ok {
        return Ok(Value::UNDEFINED);
    }
    let final_exports = host.get_property(frame.module_obj, &PropertyKey::from_utf8("exports"))?;
    cache_cjs_export(host, path, final_exports)?;
    Ok(final_exports)
}

fn exec_cjs_from_host(
    host: &mut dyn BuiltinHost,
    path: &Path,
    js_code: &str,
) -> Result<Value, HostError> {
    if let Some(cached) = CJS_CACHE_TL.with(|c| c.borrow().get(path).copied()) {
        return Ok(cached);
    }
    let frame = prepare_cjs_frame(host, path, js_code)?;
    let eval_res = host.eval_script(&frame.wrapped);
    let ok = eval_res.is_ok();
    let final_exports = finish_cjs_frame(host, path, frame, ok)?;
    eval_res?;
    Ok(final_exports)
}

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

/// Especificadores de módulos nativos do Node aceitos em `import ... from` (C.1).
const NODE_BUILTINS: &[&str] = &[
    "assert",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "dns/promises",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "net",
    "os",
    "path",
    "process",
    "querystring",
    "readline",
    "sqlite",
    "stream",
    "stream/web",
    "string_decoder",
    "test",
    "timers",
    "timers/promises",
    "tls",
    "tty",
    "url",
    "util",
    "vm",
    "worker_threads",
    "zlib",
];

/// `true` quando o especificador é um builtin do Node (`node:*` ou nome nu).
pub fn is_node_builtin(specifier: &str) -> bool {
    let name = specifier
        .strip_prefix("node:")
        .or_else(|| specifier.strip_prefix("atom:"))
        .unwrap_or(specifier);
    NODE_BUILTINS.contains(&name)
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

    // Tenta adicionar extensões na ordem RT-08 (inclusive quando o nome tem ponto, ex.: `./util.inspect`)
    for ext in ENTRY_EXTENSIONS {
        let with_ext = PathBuf::from(format!("{}.{ext}", candidate.display()));
        if with_ext.is_file() && !is_declaration_file(&with_ext) {
            return Ok(normalize_path(&with_ext));
        }
    }
    let with_json = PathBuf::from(format!("{}.json", candidate.display()));
    if with_json.is_file() {
        return Ok(normalize_path(&with_json));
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
    resolve_node_modules_with_entry(specifier, start_dir, true)
}

fn resolve_node_modules_commonjs(specifier: &str, start_dir: &Path) -> Option<PathBuf> {
    resolve_node_modules_with_entry(specifier, start_dir, false)
}

fn resolve_node_modules_with_entry(
    specifier: &str,
    start_dir: &Path,
    prefer_module: bool,
) -> Option<PathBuf> {
    let mut dir = Some(start_dir);
    while let Some(cur) = dir {
        let nm = cur.join("node_modules").join(specifier);
        if nm.is_file() && !is_declaration_file(&nm) {
            return Some(normalize_path(&nm));
        }
        if nm.is_dir() {
            let pkg = nm.join("package.json");
            if let Ok(raw) = std::fs::read_to_string(&pkg) {
                if let Some(main_field) = extract_package_entry(&raw, prefer_module) {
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

fn resolve_commonjs_module_path(specifier: &str, base_dir: &Path) -> Result<PathBuf, VmError> {
    let clean = specifier.replace('/', std::path::MAIN_SEPARATOR_STR);
    if !Path::new(&clean).is_absolute() && !clean.starts_with('.') {
        if let Some(found) = resolve_node_modules_commonjs(specifier, base_dir) {
            return Ok(found);
        }
    }
    resolve_module_path(specifier, base_dir)
}

fn extract_package_entry(json_text: &str, prefer_module: bool) -> Option<String> {
    let keys = if prefer_module {
        ["\"module\"", "\"main\""]
    } else {
        ["\"main\"", "\"module\""]
    };
    for key in keys {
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
                    if is_node_builtin(&spec) {
                        let require_call = format!("globalThis.require({spec:?})");
                        if let Some(binding) = lhs.strip_prefix("* as ") {
                            out.push_str(&format!("const {} = {require_call};\n", binding.trim()));
                        } else {
                            out.push_str(&format!("const {lhs} = {require_call};\n"));
                        }
                        continue;
                    }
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
        let frame = prepare_cjs_frame(ctx.host_mut(), path, js_code).map_err(VmError::from)?;
        let eval_res = ctx.eval_script(&frame.wrapped);
        let final_exports = finish_cjs_frame(ctx.host_mut(), path, frame, eval_res.is_ok())
            .map_err(VmError::from)?;
        eval_res?;
        let _fg = ctx.pin(final_exports);
        std::mem::forget(_fg);
        self.cjs_cache.insert(path.to_path_buf(), final_exports);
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
