use std::ffi::{CStr, c_void};
use std::sync::{Arc, Mutex};
use std::thread;

use atom_vm::{PropertyDescriptor, PropertyKey, Value};

use crate::env::{AsyncWorkState, DeferredState, FinalizerEntry, NapiEnv, TsfnState};
use crate::types::{
    NAPI_AUTO_LENGTH, napi_async_complete_callback, napi_async_execute_callback, napi_async_work,
    napi_callback, napi_deferred, napi_env, napi_escapable_handle_scope, napi_finalize,
    napi_handle_scope, napi_node_version, napi_property_descriptor, napi_ref, napi_status,
    napi_threadsafe_function, napi_threadsafe_function_call_js, napi_threadsafe_function_call_mode,
    napi_threadsafe_function_release_mode, napi_value,
};

unsafe fn env_mut<'a>(env: napi_env) -> Result<&'a mut NapiEnv, napi_status> {
    if env.is_null() {
        return Err(napi_status::napi_invalid_arg);
    }
    // SAFETY: chamadores da ABI C garantem `napi_env` válido na thread atual.
    Ok(unsafe { &mut *env })
}

// ============================================================================
// NA-03: Handle scopes, References, Wrap & Finalizers
// ============================================================================

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_open_handle_scope(
    env: napi_env,
    result: *mut napi_handle_scope,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let s = e.open_scope(false);
    // SAFETY: `result` não é nulo.
    unsafe { *result = s };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_close_handle_scope(
    env: napi_env,
    scope: napi_handle_scope,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    e.close_scope(scope)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_open_escapable_handle_scope(
    env: napi_env,
    result: *mut napi_escapable_handle_scope,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let s = e.open_scope(true);
    // SAFETY: `result` não é nulo.
    unsafe { *result = s };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_close_escapable_handle_scope(
    env: napi_env,
    scope: napi_escapable_handle_scope,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    e.close_scope(scope)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_escape_handle(
    env: napi_env,
    scope: napi_escapable_handle_scope,
    escapee: napi_value,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let scope_idx = scope as usize;
    if scope_idx == 0 || scope_idx != e.scopes.len() {
        return napi_status::napi_handle_scope_mismatch;
    }
    if !e.scopes[scope_idx - 1].escapable {
        return napi_status::napi_handle_scope_mismatch;
    }
    if e.scopes[scope_idx - 1].escaped {
        return napi_status::napi_escape_called_twice;
    }
    let Some(val) = e.get_value(escapee) else {
        return napi_status::napi_invalid_arg;
    };
    e.scopes[scope_idx - 1].escaped = true;
    // Move o handle para o escopo pai inserindo antes de `start_slot`.
    let start = e.scopes[scope_idx - 1].start_slot;
    let guard = e.ctx.pin(val);
    e.handles.insert(
        start,
        crate::env::HandleSlot {
            value: val,
            _guard: guard,
        },
    );
    e.scopes[scope_idx - 1].start_slot += 1;
    let escaped_handle = (start + 1) as napi_value;
    // SAFETY: `result` não é nulo.
    unsafe { *result = escaped_handle };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_reference(
    env: napi_env,
    value: napi_value,
    initial_refcount: u32,
    result: *mut napi_ref,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(value) else {
        return napi_status::napi_invalid_arg;
    };
    let r = e.create_ref(val, initial_refcount);
    // SAFETY: `result` não é nulo.
    unsafe { *result = r };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_delete_reference(env: napi_env, r: napi_ref) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    e.refs.remove(&(r as usize));
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_reference_ref(
    env: napi_env,
    r: napi_ref,
    result: *mut u32,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(entry) = e.refs.get_mut(&(r as usize)) else {
        return napi_status::napi_invalid_arg;
    };
    entry.refcount += 1;
    let val = entry.value;
    let rc = entry.refcount;
    if entry.guard.is_none() {
        let g = e.ctx.pin(val);
        if let Some(ent) = e.refs.get_mut(&(r as usize)) {
            ent.guard = Some(g);
        }
    }
    if !result.is_null() {
        // SAFETY: `result` não é nulo.
        unsafe { *result = rc };
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_reference_unref(
    env: napi_env,
    r: napi_ref,
    result: *mut u32,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(entry) = e.refs.get_mut(&(r as usize)) else {
        return napi_status::napi_invalid_arg;
    };
    if entry.refcount == 0 {
        return napi_status::napi_generic_failure;
    }
    entry.refcount -= 1;
    let rc = entry.refcount;
    if rc == 0 {
        entry.guard = None;
    }
    if !result.is_null() {
        // SAFETY: `result` não é nulo.
        unsafe { *result = rc };
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_reference_value(
    env: napi_env,
    r: napi_ref,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(entry) = e.refs.get(&(r as usize)) else {
        return napi_status::napi_invalid_arg;
    };
    let val = entry.value;
    let h = if entry.refcount == 0
        && val
            .as_cell()
            .is_some_and(|c| !e.ctx.host().heap().is_alive(c))
    {
        std::ptr::null_mut()
    } else {
        e.make_handle(val)
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_wrap(
    env: napi_env,
    js_object: napi_value,
    native_object: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_ref,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(js_object) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(cell) = val.as_cell() else {
        return napi_status::napi_object_expected;
    };
    e.wraps.insert(
        cell.get(),
        (
            native_object,
            FinalizerEntry {
                finalize_cb,
                data: native_object,
                hint: finalize_hint,
            },
        ),
    );
    if !result.is_null() {
        let r = e.create_ref(val, 0);
        // SAFETY: `result` não é nulo.
        unsafe { *result = r };
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_unwrap(
    env: napi_env,
    js_object: napi_value,
    result: *mut *mut c_void,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(js_object) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(cell) = val.as_cell() else {
        return napi_status::napi_object_expected;
    };
    let Some((ptr, _)) = e.wraps.get(&cell.get()) else {
        return napi_status::napi_invalid_arg;
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = *ptr };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_remove_wrap(
    env: napi_env,
    js_object: napi_value,
    result: *mut *mut c_void,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(js_object) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(cell) = val.as_cell() else {
        return napi_status::napi_object_expected;
    };
    let Some((ptr, _)) = e.wraps.remove(&cell.get()) else {
        return napi_status::napi_invalid_arg;
    };
    if !result.is_null() {
        // SAFETY: `result` não é nulo.
        unsafe { *result = ptr };
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_add_finalizer(
    env: napi_env,
    js_object: napi_value,
    finalize_data: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_ref,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(js_object) else {
        return napi_status::napi_invalid_arg;
    };
    e.finalizers.push(FinalizerEntry {
        finalize_cb,
        data: finalize_data,
        hint: finalize_hint,
    });
    if !result.is_null() {
        let r = e.create_ref(val, 0);
        // SAFETY: `result` não é nulo.
        unsafe { *result = r };
    }
    napi_status::napi_ok
}

// ============================================================================
// NA-04: Async work, ThreadsafeFunction & Promises
// ============================================================================

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_async_work(
    env: napi_env,
    _async_resource: napi_value,
    _async_resource_name: napi_value,
    execute: napi_async_execute_callback,
    complete: napi_async_complete_callback,
    data: *mut c_void,
    result: *mut napi_async_work,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let id = e.next_async_id;
    e.next_async_id += 1;
    e.async_works.insert(
        id,
        Box::new(AsyncWorkState {
            execute,
            complete,
            data,
            cancelled: false,
            completed: false,
        }),
    );
    // SAFETY: `result` não é nulo.
    unsafe { *result = id as napi_async_work };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_delete_async_work(
    env: napi_env,
    work: napi_async_work,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    e.async_works.remove(&(work as usize));
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_queue_async_work(
    env: napi_env,
    work: napi_async_work,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let id = work as usize;
    let Some(state) = e.async_works.get(&id) else {
        return napi_status::napi_invalid_arg;
    };
    let exec_fn = state.execute;
    let data_addr = state.data as usize;
    let env_addr = env as usize;
    let tx = e.completed_async_tx.clone();
    thread::spawn(move || {
        if let Some(f) = exec_fn {
            // SAFETY: `execute` roda no worker thread conforme especificação Node-API.
            unsafe { f(env_addr as napi_env, data_addr as *mut c_void) };
        }
        let _ = tx.send(id);
    });
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_cancel_async_work(
    env: napi_env,
    work: napi_async_work,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(state) = e.async_works.get_mut(&(work as usize)) else {
        return napi_status::napi_invalid_arg;
    };
    state.cancelled = true;
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_threadsafe_function(
    env: napi_env,
    func: napi_value,
    _async_resource: napi_value,
    _async_resource_name: napi_value,
    _max_queue_size: usize,
    initial_thread_count: usize,
    thread_finalize_data: *mut c_void,
    thread_finalize_cb: napi_finalize,
    context: *mut c_void,
    call_js_cb: napi_threadsafe_function_call_js,
    result: *mut napi_threadsafe_function,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let js_cb = e.get_value(func).unwrap_or(Value::UNDEFINED);
    let guard = e.ctx.pin(js_cb);
    let id = e.next_tsfn_id;
    e.next_tsfn_id += 1;
    e.tsfns.insert(
        id,
        Box::new(TsfnState {
            js_callback: js_cb,
            _guard: guard,
            context,
            call_js: call_js_cb,
            finalize_cb: thread_finalize_cb,
            finalize_data: thread_finalize_data,
            refcount: initial_thread_count.max(1),
            closing: false,
            queue: Arc::new(Mutex::new(Vec::new())),
        }),
    );
    // SAFETY: `result` não é nulo.
    unsafe { *result = id as napi_threadsafe_function };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_acquire_threadsafe_function(
    func: napi_threadsafe_function,
) -> napi_status {
    if func.is_null() {
        return napi_status::napi_invalid_arg;
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_release_threadsafe_function(
    func: napi_threadsafe_function,
    _mode: napi_threadsafe_function_release_mode,
) -> napi_status {
    if func.is_null() {
        return napi_status::napi_invalid_arg;
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_call_threadsafe_function(
    env: napi_env,
    func: napi_threadsafe_function,
    data: *mut c_void,
    _mode: napi_threadsafe_function_call_mode,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(tsfn) = e.tsfns.get(&(func as usize)) else {
        return napi_status::napi_invalid_arg;
    };
    if tsfn.closing {
        return napi_status::napi_closing;
    }
    tsfn.queue.lock().expect("tsfn queue").push(data as usize);
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_promise(
    env: napi_env,
    deferred: *mut napi_deferred,
    promise: *mut napi_value,
) -> napi_status {
    if deferred.is_null() || promise.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let id = e.next_deferred_id;
    e.next_deferred_id += 1;
    e.deferreds.insert(id, DeferredState { resolved: None });
    let Ok(p) = e.ctx.eval_expression("Promise.resolve()") else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(p);
    // SAFETY: `deferred` e `promise` não são nulos.
    unsafe {
        *deferred = id as napi_deferred;
        *promise = h;
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_resolve_deferred(
    env: napi_env,
    deferred: napi_deferred,
    resolution: napi_value,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let val = e.get_value(resolution).unwrap_or(Value::UNDEFINED);
    if let Some(d) = e.deferreds.get_mut(&(deferred as usize)) {
        d.resolved = Some(Ok(val));
        napi_status::napi_ok
    } else {
        napi_status::napi_invalid_arg
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_reject_deferred(
    env: napi_env,
    deferred: napi_deferred,
    rejection: napi_value,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let val = e.get_value(rejection).unwrap_or(Value::UNDEFINED);
    if let Some(d) = e.deferreds.get_mut(&(deferred as usize)) {
        d.resolved = Some(Err(val));
        napi_status::napi_ok
    } else {
        napi_status::napi_invalid_arg
    }
}

// ============================================================================
// NA-05: Version, Instance Data, Classes & Properties
// ============================================================================

static NODE_RELEASE: &[u8] = b"node\0";
static NODE_VERSION_INFO: napi_node_version = napi_node_version {
    major: 26,
    minor: 15,
    patch: 0,
    release: NODE_RELEASE.as_ptr() as *const i8,
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_version(_env: napi_env, result: *mut u32) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    // SAFETY: `result` não é nulo; Node.js 26 suporta N-API v9.
    unsafe { *result = 9 };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_node_version(
    _env: napi_env,
    version: *mut *const napi_node_version,
) -> napi_status {
    if version.is_null() {
        return napi_status::napi_invalid_arg;
    }
    // SAFETY: `NODE_VERSION_INFO` é estático.
    unsafe { *version = &NODE_VERSION_INFO };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_instance_data(
    env: napi_env,
    data: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    e.instance_data = Some((
        data,
        Some(FinalizerEntry {
            finalize_cb,
            data,
            hint: finalize_hint,
        }),
    ));
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_instance_data(
    env: napi_env,
    data: *mut *mut c_void,
) -> napi_status {
    if data.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let ptr = e
        .instance_data
        .as_ref()
        .map_or(std::ptr::null_mut(), |(p, _)| *p);
    // SAFETY: `data` não é nulo.
    unsafe { *data = ptr };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_define_properties(
    env: napi_env,
    object: napi_value,
    property_count: usize,
    properties: *const napi_property_descriptor,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(obj) = e.get_value(object) else {
        return napi_status::napi_invalid_arg;
    };
    if property_count == 0 {
        return napi_status::napi_ok;
    }
    if properties.is_null() {
        return napi_status::napi_invalid_arg;
    }
    // SAFETY: `properties` tem `property_count` elementos válidos.
    let slice = unsafe { std::slice::from_raw_parts(properties, property_count) };
    for desc in slice {
        let name = if !desc.utf8name.is_null() {
            // SAFETY: `utf8name` é string C terminada em NUL.
            unsafe { CStr::from_ptr(desc.utf8name) }
                .to_string_lossy()
                .into_owned()
        } else if let Some(nv) = e.get_value(desc.name) {
            e.ctx.format_value(nv).unwrap_or_default()
        } else {
            return napi_status::napi_name_expected;
        };
        let val = if desc.method.is_some() {
            let mut fn_h = std::ptr::null_mut();
            // SAFETY: `fn_h` é local válida.
            let st = unsafe {
                crate::values::napi_create_function(
                    env,
                    desc.utf8name,
                    NAPI_AUTO_LENGTH,
                    desc.method,
                    desc.data,
                    &mut fn_h,
                )
            };
            if st != napi_status::napi_ok {
                return st;
            }
            e.get_value(fn_h).unwrap_or(Value::UNDEFINED)
        } else {
            e.get_value(desc.value).unwrap_or(Value::UNDEFINED)
        };
        let _ = e.ctx.host_mut().define_own_property(
            obj,
            &PropertyKey::from_utf8(&name),
            PropertyDescriptor {
                value: Some(val),
                writable: Some(true),
                enumerable: Some(true),
                configurable: Some(true),
                ..Default::default()
            },
        );
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_define_class(
    env: napi_env,
    utf8name: *const i8,
    length: usize,
    constructor: napi_callback,
    data: *mut c_void,
    property_count: usize,
    properties: *const napi_property_descriptor,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let mut ctor_h = std::ptr::null_mut();
    // SAFETY: `ctor_h` é local válida.
    let st = unsafe {
        crate::values::napi_create_function(env, utf8name, length, constructor, data, &mut ctor_h)
    };
    if st != napi_status::napi_ok {
        return st;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let obj_proto = e.ctx.host().intrinsics().object_proto;
    let proto_val = e
        .ctx
        .host_mut()
        .alloc_object(obj_proto)
        .unwrap_or(Value::UNDEFINED);
    let proto_h = e.make_handle(proto_val);
    if let Some(ctor_val) = e.get_value(ctor_h) {
        let _ = e.ctx.host_mut().set_property(
            ctor_val,
            &PropertyKey::from_utf8("prototype"),
            proto_val,
        );
    }
    if property_count > 0 {
        // SAFETY: `properties` tem `property_count` descritores válidos.
        let st = unsafe { napi_define_properties(env, proto_h, property_count, properties) };
        if st != napi_status::napi_ok {
            return st;
        }
    }
    // SAFETY: `result` não é nulo.
    unsafe { *result = ctor_h };
    napi_status::napi_ok
}
