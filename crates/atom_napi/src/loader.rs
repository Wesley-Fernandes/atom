use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use atom_vm::{Value, VmError};

use crate::env::NapiEnv;
use crate::types::{napi_env, napi_module, napi_value};

static LAST_MODULE: Mutex<Option<usize>> = Mutex::new(None);
static DELAY_LOAD_TABLE: OnceLock<Vec<(&'static str, usize)>> = OnceLock::new();

/// Registra um módulo Node-API (exportado como `napi_module_register` para addons `.node`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_module_register(mod_ptr: *mut napi_module) {
    if mod_ptr.is_null() {
        return;
    }
    if let Ok(mut guard) = LAST_MODULE.lock() {
        *guard = Some(mod_ptr as usize);
    }
}

/// Tabela de resolução para delay-load de `node.exe` no Windows (NA-01).
pub fn resolve_napi_symbol(name: &str) -> Option<usize> {
    let table = DELAY_LOAD_TABLE.get_or_init(|| {
        vec![
            (
                "napi_module_register",
                napi_module_register as *const () as usize,
            ),
            (
                "napi_get_undefined",
                crate::values::napi_get_undefined as *const () as usize,
            ),
            (
                "napi_get_null",
                crate::values::napi_get_null as *const () as usize,
            ),
            (
                "napi_get_boolean",
                crate::values::napi_get_boolean as *const () as usize,
            ),
            (
                "napi_create_int32",
                crate::values::napi_create_int32 as *const () as usize,
            ),
            (
                "napi_create_double",
                crate::values::napi_create_double as *const () as usize,
            ),
            (
                "napi_create_string_utf8",
                crate::values::napi_create_string_utf8 as *const () as usize,
            ),
            (
                "napi_create_object",
                crate::values::napi_create_object as *const () as usize,
            ),
            (
                "napi_create_array",
                crate::values::napi_create_array as *const () as usize,
            ),
            (
                "napi_create_function",
                crate::values::napi_create_function as *const () as usize,
            ),
            (
                "napi_open_handle_scope",
                crate::scopes::napi_open_handle_scope as *const () as usize,
            ),
            (
                "napi_close_handle_scope",
                crate::scopes::napi_close_handle_scope as *const () as usize,
            ),
            (
                "napi_create_reference",
                crate::scopes::napi_create_reference as *const () as usize,
            ),
            (
                "napi_delete_reference",
                crate::scopes::napi_delete_reference as *const () as usize,
            ),
            (
                "napi_create_async_work",
                crate::scopes::napi_create_async_work as *const () as usize,
            ),
            (
                "napi_create_threadsafe_function",
                crate::scopes::napi_create_threadsafe_function as *const () as usize,
            ),
        ]
    });
    table
        .iter()
        .find(|&&(k, _)| k == name)
        .map(|&(_, addr)| addr)
}

/// Carrega um addon `.node` em disco no Windows/Unix sem derrubar o processo em arquivo inválido.
pub fn load_node_addon(env: &mut NapiEnv, path: &Path) -> Result<Value, VmError> {
    if !path.is_file() {
        return Err(VmError::Runtime(format!(
            "Cannot load .node addon: file not found '{}'",
            path.display()
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| VmError::Runtime(format!("Failed to read addon '{}': {e}", path.display())))?;
    #[cfg(target_os = "windows")]
    if bytes.len() < 2 || &bytes[0..2] != b"MZ" {
        return Err(VmError::Runtime(format!(
            "Invalid PE/DLL .node addon '{}'",
            path.display()
        )));
    }

    #[cfg(target_os = "windows")]
    {
        load_windows_dll(env, path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (env, bytes);
        Err(VmError::Runtime(
            "Dynamic .node loading is supported on Windows".to_string(),
        ))
    }
}

/// Inicializa um módulo N-API em memória (usado por addons estáticos e testes).
pub fn init_in_process_module(
    env: &mut NapiEnv,
    module: &mut napi_module,
) -> Result<Value, VmError> {
    // SAFETY: `napi_module_register` recebe ponteiro válido para `module` local.
    unsafe { napi_module_register(module as *mut napi_module) };
    let obj_proto = env.ctx.host().intrinsics().object_proto;
    let exports = env.ctx.host_mut().alloc_object(obj_proto)?;
    let _g = env.ctx.pin(exports);
    let exports_handle = env.make_handle(exports);
    let env_ptr: napi_env = env as *mut NapiEnv;
    if let Some(init_fn) = module.nm_register_func {
        // SAFETY: `env_ptr` e `exports_handle` são válidos durante a inicialização síncrona.
        let ret = unsafe { init_fn(env_ptr, exports_handle) };
        if let Some(v) = env.get_value(ret) {
            return Ok(v);
        }
    }
    Ok(exports)
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(lpLibFileName: *const u16) -> *mut c_void;
    fn GetProcAddress(hModule: *mut c_void, lpProcName: *const i8) -> *mut c_void;
    fn FreeLibrary(hLibModule: *mut c_void) -> i32;
}

#[cfg(target_os = "windows")]
fn load_windows_dll(env: &mut NapiEnv, path: &Path) -> Result<Value, VmError> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    if let Ok(mut guard) = LAST_MODULE.lock() {
        *guard = None;
    }
    // SAFETY: `wide` é terminado em NUL; verificamos retorno nulo antes de usar.
    let hmod = unsafe { LoadLibraryW(wide.as_ptr()) };
    if hmod.is_null() {
        return Err(VmError::Runtime(format!(
            "LoadLibraryW failed for '{}'",
            path.display()
        )));
    }
    let obj_proto = env.ctx.host().intrinsics().object_proto;
    let exports = env.ctx.host_mut().alloc_object(obj_proto)?;
    let _g = env.ctx.pin(exports);
    let exports_handle = env.make_handle(exports);
    let env_ptr: napi_env = env as *mut NapiEnv;

    if let Some(mod_addr) = LAST_MODULE.lock().ok().and_then(|g| *g) {
        let mod_ptr = mod_addr as *mut napi_module;
        // SAFETY: `mod_ptr` foi registrado por `napi_module_register` durante `DllMain`/CRT init.
        let reg_fn = unsafe { (*mod_ptr).nm_register_func };
        if let Some(init_fn) = reg_fn {
            // SAFETY: `env_ptr` e `exports_handle` válidos.
            let ret = unsafe { init_fn(env_ptr, exports_handle) };
            if let Some(v) = env.get_value(ret) {
                return Ok(v);
            }
        }
        return Ok(exports);
    }

    let sym = c"napi_register_module_v1";
    // SAFETY: `hmod` é módulo válido e `sym` é terminado em NUL.
    let proc = unsafe { GetProcAddress(hmod, sym.as_ptr()) };
    if !proc.is_null() {
        type InitV1 = unsafe extern "C" fn(napi_env, napi_value) -> napi_value;
        // SAFETY: `napi_register_module_v1` tem assinatura `InitV1` segundo a ABI Node-API.
        let init_v1: InitV1 = unsafe { std::mem::transmute(proc) };
        // SAFETY: `env_ptr` e `exports_handle` válidos.
        let ret = unsafe { init_v1(env_ptr, exports_handle) };
        if let Some(v) = env.get_value(ret) {
            return Ok(v);
        }
        return Ok(exports);
    }

    // SAFETY: `hmod` não possui ponto de entrada N-API; liberamos a biblioteca.
    unsafe { FreeLibrary(hmod) };
    let _ = c"atom";
    Err(VmError::Runtime(format!(
        "Addon '{}' does not export a valid N-API module",
        path.display()
    )))
}
