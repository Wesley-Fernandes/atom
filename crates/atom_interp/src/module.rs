//! Módulos ES: carregamento, cache, ciclos e namespace de exportações (BC-11).

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use atom_bytecode::{Constant, FunctionInfo, Op};
use atom_value::Value;

use crate::RuntimeError;
use crate::interp::Interpreter;
use crate::object::{alloc_object_value, define_own_data, is_object_like, own_keys};
use crate::stack::FrameState;
use crate::vm_ops::{get_property_value, register, set_acc};

fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            other => result.push(other.as_os_str()),
        }
    }
    result
}

fn resolve_specifier(base_spec: Option<&str>, specifier: &str) -> String {
    if !(specifier.starts_with("./") || specifier.starts_with("../")) {
        return specifier.to_string();
    }
    let base = base_spec
        .and_then(|spec| Path::new(spec).parent())
        .unwrap_or_else(|| Path::new(""));
    let resolved = normalize(&base.join(specifier));
    let mut text = resolved.to_string_lossy().replace('\\', "/");
    if !base_spec
        .map(|s| s.starts_with('/') || s.contains(':'))
        .unwrap_or(false)
        && !text.starts_with("./")
    {
        text = format!("./{text}");
    }
    text
}

fn specifier_text(interp: &Interpreter, pc: usize, index: u32) -> Result<String, RuntimeError> {
    let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
    match frame.function().constants.get(index as usize) {
        Some(Constant::String(units)) => Ok(String::from_utf16_lossy(units)),
        Some(_) => Err(RuntimeError::TypeError(
            "módulo exige nome em string".to_string(),
        )),
        None => Err(RuntimeError::InvalidConstant { pc, index }),
    }
}

impl Interpreter {
    /// Registra um módulo ES pelo especificador (ex.: `./m.js`).
    pub fn register_module(&mut self, specifier: &str, source: &str) -> Result<(), RuntimeError> {
        let info = atom_compiler::compile_module(source)
            .map_err(|error| RuntimeError::SyntaxError(error.to_string()))?;
        self.runtime
            .module_functions
            .insert(specifier.to_string(), info);
        Ok(())
    }

    /// Define o diretório base para carregar módulos de arquivos.
    pub fn set_module_base(&mut self, path: impl Into<PathBuf>) {
        self.runtime.module_base = Some(path.into());
    }

    fn load_module_function(&mut self, specifier: &str) -> Result<Rc<FunctionInfo>, RuntimeError> {
        if let Some(info) = self.runtime.module_functions.get(specifier) {
            return Ok(info.clone());
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(base) = &self.runtime.module_base {
            candidates.push(base.join(specifier));
        }
        candidates.push(PathBuf::from(specifier));
        for candidate in candidates {
            if let Ok(source) = std::fs::read_to_string(&candidate) {
                let info = atom_compiler::compile_module(&source)
                    .map_err(|error| RuntimeError::SyntaxError(error.to_string()))?;
                self.runtime
                    .module_functions
                    .insert(specifier.to_string(), info.clone());
                return Ok(info);
            }
        }
        Err(RuntimeError::TypeError(format!(
            "Cannot find module '{specifier}'"
        )))
    }

    fn push_module_frame(
        &mut self,
        specifier: &str,
        info: Rc<FunctionInfo>,
        placeholder: Value,
        nested_root: bool,
    ) -> Result<(), RuntimeError> {
        let env = self
            .runtime
            .global_env
            .map(Value::from_cell)
            .unwrap_or(Value::UNDEFINED);
        let state = FrameState {
            env,
            callee: Value::UNDEFINED,
            this: Value::UNDEFINED,
            new_target: Value::UNDEFINED,
            arguments: Value::UNDEFINED,
            is_construct: false,
        };
        let caller = self.stack.depth().checked_sub(1);
        self.stack
            .push_call(info, caller, state, nested_root, &[])?;
        if let Some(frame) = self.stack.top_mut() {
            frame.module_spec = Some(specifier.to_string());
            frame.module_placeholder = placeholder;
        }
        Ok(())
    }

    /// Executa um módulo registrado ou carregado de arquivo pelo especificador.
    pub fn run_module(&mut self, specifier: &str) -> Result<Value, RuntimeError> {
        if !self.stack.is_empty() {
            return Err(RuntimeError::StackNotEmpty);
        }
        let result = self.run_module_inner(specifier);
        match result {
            Ok(value) => Ok(value),
            Err(error) => {
                self.stack.clear();
                Err(error)
            }
        }
    }

    fn run_module_inner(&mut self, specifier: &str) -> Result<Value, RuntimeError> {
        if let Some(cached) = self.runtime.module_cache.get(specifier).copied() {
            return Ok(cached);
        }
        let info = self.load_module_function(specifier)?;
        let placeholder = alloc_object_value(&mut self.runtime)?;
        let held = self.runtime.keep(placeholder);
        self.runtime
            .module_cache
            .insert(specifier.to_string(), held);
        self.push_module_frame(specifier, info, held, true)?;
        let value = self.run_loop()?;
        self.drain_microtasks()?;
        Ok(value)
    }

    /// Compila e executa código de módulo ES.
    pub fn run_module_source(&mut self, source: &str) -> Result<Value, RuntimeError> {
        self.register_module("<entry>", source)?;
        self.run_module("<entry>")
    }
}

/// Copia propriedades do objeto de exportações para o namespace preparado.
pub(crate) fn merge_exports(
    rt: &mut crate::runtime::Runtime,
    source: Value,
    placeholder: Value,
) -> Result<(), RuntimeError> {
    if !is_object_like(rt, source) && !rt.is_function(source) {
        return Ok(());
    }
    let keys = own_keys(rt, source)?;
    let guard = rt.roots.pin(source);
    for key in keys {
        if crate::object::hidden_get(rt, source, "proto").is_some()
            && key.as_utf16().first() == Some(&0)
        {
            continue;
        }
        let value = match crate::object::get_property(rt, source, &key) {
            crate::object::PropertyLookup::Data(value) => value,
            _ => continue,
        };
        let value_guard = rt.roots.pin(value);
        define_own_data(rt, placeholder, &key, value)?;
        drop(value_guard);
    }
    drop(guard);
    Ok(())
}

pub(crate) fn execute(
    interp: &mut Interpreter,
    pc: usize,
    op: Op,
    args: &[u32; 5],
) -> Result<(), RuntimeError> {
    match op {
        Op::ImportModule => {
            let raw = specifier_text(interp, pc, args[0])?;
            let base_spec = interp
                .stack
                .top()
                .and_then(|frame| frame.module_spec.clone());
            let key = resolve_specifier(base_spec.as_deref(), &raw);
            if let Some(cached) = interp.runtime.module_cache.get(&key).copied() {
                let guard = interp.runtime.roots.pin(cached);
                set_acc(interp, cached)?;
                drop(guard);
                return Ok(());
            }
            let info = interp.load_module_function(&key)?;
            let placeholder = alloc_object_value(&mut interp.runtime)?;
            let held = interp.runtime.keep(placeholder);
            interp.runtime.module_cache.insert(key.clone(), held);
            interp.push_module_frame(&key, info, held, false)?;
            Ok(())
        }
        Op::ExportStar => {
            let exports = register(interp, pc, args[0])?;
            let namespace = register(interp, pc, args[1])?;
            if is_object_like(&interp.runtime, namespace) || interp.runtime.is_function(namespace) {
                let keys = own_keys(&mut interp.runtime, namespace)?;
                let namespace_guard = interp.runtime.roots.pin(namespace);
                for key in keys {
                    if key.as_utf16() == "default".encode_utf16().collect::<Vec<u16>>().as_slice() {
                        continue;
                    }
                    let value = get_property_value(interp, namespace, &key)?;
                    let value_guard = interp.runtime.roots.pin(value);
                    define_own_data(&mut interp.runtime, exports, &key, value)?;
                    drop(value_guard);
                }
                drop(namespace_guard);
            }
            Ok(())
        }
        _ => Err(RuntimeError::UnsupportedInstruction { pc, op }),
    }
}
