use std::ffi::{CStr, c_void};

use atom_vm::{HostError, PropertyDescriptor, PropertyKey, Value};

use crate::env::{CallbackFrame, CallbackRecord, NapiEnv};
use crate::types::{
    NAPI_AUTO_LENGTH, napi_callback, napi_callback_info, napi_env, napi_status,
    napi_typedarray_type, napi_value, napi_valuetype,
};

unsafe fn env_mut<'a>(env: napi_env) -> Result<&'a mut NapiEnv, napi_status> {
    if env.is_null() {
        return Err(napi_status::napi_invalid_arg);
    }
    // SAFETY: chamadores da ABI C garantem `napi_env` válido na thread atual.
    Ok(unsafe { &mut *env })
}

unsafe fn read_utf8(ptr: *const i8, len: usize) -> Result<String, napi_status> {
    if ptr.is_null() {
        return Err(napi_status::napi_invalid_arg);
    }
    if len == NAPI_AUTO_LENGTH {
        // SAFETY: `NAPI_AUTO_LENGTH` indica string C terminada em NUL.
        let cstr = unsafe { CStr::from_ptr(ptr) };
        Ok(cstr.to_string_lossy().into_owned())
    } else {
        // SAFETY: chamador garante `len` bytes válidos em `ptr`.
        let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
        Ok(String::from_utf8_lossy(slice).into_owned())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_undefined(env: napi_env, result: *mut napi_value) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::UNDEFINED);
    // SAFETY: `result` foi verificado como não nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_null(env: napi_env, result: *mut napi_value) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::NULL);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_boolean(
    env: napi_env,
    value: bool,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::from_bool(value));
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_int32(
    env: napi_env,
    value: i32,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::from_i32(value));
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_uint32(
    env: napi_env,
    value: u32,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::from_f64(f64::from(value)));
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_int64(
    env: napi_env,
    value: i64,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::from_f64(value as f64));
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_double(
    env: napi_env,
    value: f64,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let h = e.make_handle(Value::from_f64(value));
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_string_utf8(
    env: napi_env,
    str_ptr: *const i8,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(text) = (unsafe { read_utf8(str_ptr, length) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(val) = e.ctx.host_mut().intern_utf8(&text) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(val);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_string_utf16(
    env: napi_env,
    str_ptr: *const u16,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() || str_ptr.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let units = if length == NAPI_AUTO_LENGTH {
        let mut len = 0usize;
        // SAFETY: `NAPI_AUTO_LENGTH` indica buffer UTF-16 terminado em 0.
        while unsafe { *str_ptr.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `len` unidades válidas antes do terminador 0.
        unsafe { std::slice::from_raw_parts(str_ptr, len) }
    } else {
        // SAFETY: chamador garante `length` unidades UTF-16 válidas.
        unsafe { std::slice::from_raw_parts(str_ptr, length) }
    };
    let Ok(val) = e.ctx.host_mut().alloc_string(units) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(val);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_typeof(
    env: napi_env,
    value: napi_value,
    result: *mut napi_valuetype,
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
    let ty = if val.is_undefined() {
        napi_valuetype::napi_undefined
    } else if val.is_null() {
        napi_valuetype::napi_null
    } else if val.as_bool().is_some() {
        napi_valuetype::napi_boolean
    } else if val.as_f64().is_ok() {
        napi_valuetype::napi_number
    } else if e.ctx.host().string_units(val).is_some() {
        napi_valuetype::napi_string
    } else if e.ctx.host().is_callable(val) {
        napi_valuetype::napi_function
    } else {
        napi_valuetype::napi_object
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = ty };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_bool(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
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
    let Some(b) = val.as_bool() else {
        return napi_status::napi_boolean_expected;
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = b };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_double(
    env: napi_env,
    value: napi_value,
    result: *mut f64,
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
    let Ok(n) = val.as_f64() else {
        return napi_status::napi_number_expected;
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = n };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_int32(
    env: napi_env,
    value: napi_value,
    result: *mut i32,
) -> napi_status {
    let mut d = 0.0;
    // SAFETY: `d` é variável local válida.
    let st = unsafe { napi_get_value_double(env, value, &mut d) };
    if st != napi_status::napi_ok {
        return st;
    }
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let i = if d.is_finite() {
        d.trunc() as i64 as i32
    } else {
        0
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = i };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_uint32(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    let mut d = 0.0;
    // SAFETY: `d` é variável local válida.
    let st = unsafe { napi_get_value_double(env, value, &mut d) };
    if st != napi_status::napi_ok {
        return st;
    }
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let u = if d.is_finite() {
        d.trunc() as i64 as u32
    } else {
        0
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = u };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_int64(
    env: napi_env,
    value: napi_value,
    result: *mut i64,
) -> napi_status {
    let mut d = 0.0;
    // SAFETY: `d` é variável local válida.
    let st = unsafe { napi_get_value_double(env, value, &mut d) };
    if st != napi_status::napi_ok {
        return st;
    }
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let i = if d.is_finite() { d.trunc() as i64 } else { 0 };
    // SAFETY: `result` não é nulo.
    unsafe { *result = i };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_value_string_utf8(
    env: napi_env,
    value: napi_value,
    buf: *mut i8,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(value) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(units) = e.ctx.host().string_units(val) else {
        return napi_status::napi_string_expected;
    };
    let text = String::from_utf16_lossy(&units);
    let bytes = text.as_bytes();
    if buf.is_null() {
        if !result.is_null() {
            // SAFETY: `result` não é nulo.
            unsafe { *result = bytes.len() };
        }
        return napi_status::napi_ok;
    }
    let copy_len = if bufsize == 0 {
        0
    } else {
        bytes.len().min(bufsize - 1)
    };
    // SAFETY: `buf` tem pelo menos `bufsize` bytes; copiamos `copy_len` + terminador NUL.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, copy_len);
        if bufsize > 0 {
            *buf.add(copy_len) = 0;
        }
        if !result.is_null() {
            *result = copy_len;
        }
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_object(env: napi_env, result: *mut napi_value) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let proto = e.ctx.host().intrinsics().object_proto;
    let Ok(obj) = e.ctx.host_mut().alloc_object(proto) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(obj);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_array(env: napi_env, result: *mut napi_value) -> napi_status {
    // SAFETY: delega para `napi_create_array_with_length`.
    unsafe { napi_create_array_with_length(env, 0, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_array_with_length(
    env: napi_env,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(arr) = e.ctx.host_mut().alloc_array(length) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(arr);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_array_length(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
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
    let Ok(len_v) = e
        .ctx
        .host_mut()
        .get_property(val, &PropertyKey::from_utf8("length"))
    else {
        return napi_status::napi_array_expected;
    };
    let len = len_v.as_f64().unwrap_or(0.0) as u32;
    // SAFETY: `result` não é nulo.
    unsafe { *result = len };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const i8,
    value: napi_value,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let (Some(obj), Some(val)) = (e.get_value(object), e.get_value(value)) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(name) = (unsafe { read_utf8(utf8name, NAPI_AUTO_LENGTH) }) else {
        return napi_status::napi_invalid_arg;
    };
    let desc = PropertyDescriptor {
        value: Some(val),
        writable: Some(true),
        enumerable: Some(true),
        configurable: Some(true),
        ..Default::default()
    };
    match e
        .ctx
        .host_mut()
        .define_own_property(obj, &PropertyKey::from_utf8(&name), desc)
    {
        Ok(_) => napi_status::napi_ok,
        Err(_) => napi_status::napi_generic_failure,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const i8,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(obj) = e.get_value(object) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(name) = (unsafe { read_utf8(utf8name, NAPI_AUTO_LENGTH) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(val) = e
        .ctx
        .host_mut()
        .get_property(obj, &PropertyKey::from_utf8(&name))
    else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(val);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_has_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const i8,
    result: *mut bool,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(obj) = e.get_value(object) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(name) = (unsafe { read_utf8(utf8name, NAPI_AUTO_LENGTH) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(has) = e
        .ctx
        .host_mut()
        .has_property(obj, &PropertyKey::from_utf8(&name))
    else {
        return napi_status::napi_generic_failure;
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = has };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_set_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    value: napi_value,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let (Some(obj), Some(val)) = (e.get_value(object), e.get_value(value)) else {
        return napi_status::napi_invalid_arg;
    };
    match e
        .ctx
        .host_mut()
        .set_property(obj, &PropertyKey::from_utf8(&index.to_string()), val)
    {
        Ok(_) => napi_status::napi_ok,
        Err(_) => napi_status::napi_generic_failure,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(obj) = e.get_value(object) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(val) = e
        .ctx
        .host_mut()
        .get_property(obj, &PropertyKey::from_utf8(&index.to_string()))
    else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(val);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_function(
    env: napi_env,
    utf8name: *const i8,
    length: usize,
    cb: napi_callback,
    data: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let name = if utf8name.is_null() {
        "anonymous".to_string()
    } else {
        (unsafe { read_utf8(utf8name, length) }).unwrap_or_else(|_| "anonymous".to_string())
    };
    let rec_idx = e.callbacks.len();
    e.callbacks.push(CallbackRecord { cb, data });

    let env_addr = env as usize;
    let trampoline = format!(
        "(function(...args) {{ return __atom_napi_invoke({env_addr}, {rec_idx}, this, args); }})"
    );
    let _ = name;
    let Ok(fn_val) = e.ctx.eval_expression(&trampoline) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(fn_val);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

/// Instala o despachante `__atom_napi_invoke` no `VmContext` do `NapiEnv`.
pub fn install_napi_dispatcher(env: &mut NapiEnv) -> Result<(), atom_vm::VmError> {
    env.ctx
        .register_global_fn("__atom_napi_invoke", 4, |host, _this, args| {
            let env_addr = args.first().and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
            let rec_idx = args.get(1).and_then(|v| v.as_f64().ok()).unwrap_or(0.0) as usize;
            let this_arg = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            let arr_arg = args.get(3).copied().unwrap_or(Value::UNDEFINED);

            let len = host
                .get_property(arr_arg, &PropertyKey::from_utf8("length"))?
                .as_f64()
                .unwrap_or(0.0) as usize;
            let mut js_args = Vec::with_capacity(len);
            for i in 0..len {
                js_args.push(host.get_property(arr_arg, &PropertyKey::from_utf8(&i.to_string()))?);
            }

            let env_ptr = env_addr as napi_env;
            if env_ptr.is_null() {
                return Err(HostError::Error("Invalid NapiEnv".to_string()));
            }
            // SAFETY: `env_ptr` é o ponteiro vivo do `NapiEnv` dono deste `VmContext`.
            let e = unsafe { &mut *env_ptr };
            let (cb_fn, data) = match e.callbacks.get(rec_idx) {
                Some(r) => (r.cb, r.data),
                None => return Err(HostError::Error("Invalid N-API callback index".to_string())),
            };
            let scope = e.open_scope(false);
            e.callback_frames.push(CallbackFrame {
                this: this_arg,
                args: js_args,
                data,
            });
            let info_ptr = e.callback_frames.len() as napi_callback_info;
            let ret_handle = if let Some(f) = cb_fn {
                // SAFETY: `env_ptr` e `info_ptr` são válidos durante a execução do callback.
                unsafe { f(env_ptr, info_ptr) }
            } else {
                std::ptr::null_mut()
            };
            let ret_val = e.get_value(ret_handle).unwrap_or(Value::UNDEFINED);
            let pending = e.pending_exception.take();
            e.callback_frames.pop();
            e.close_scope(scope);
            if let Some(exc) = pending {
                return Err(HostError::Thrown(exc));
            }
            Ok(ret_val)
        })?;
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_cb_info(
    env: napi_env,
    cbinfo: napi_callback_info,
    argc: *mut usize,
    argv: *mut napi_value,
    this_arg: *mut napi_value,
    data: *mut *mut c_void,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let frame_idx = cbinfo as usize;
    if frame_idx == 0 || frame_idx > e.callback_frames.len() {
        return napi_status::napi_invalid_arg;
    }
    let (this_val, args_vec, data_ptr) = {
        let f = &e.callback_frames[frame_idx - 1];
        (f.this, f.args.clone(), f.data)
    };
    if !this_arg.is_null() {
        let h = e.make_handle(this_val);
        // SAFETY: `this_arg` não é nulo.
        unsafe { *this_arg = h };
    }
    if !data.is_null() {
        // SAFETY: `data` não é nulo.
        unsafe { *data = data_ptr };
    }
    if !argc.is_null() {
        // SAFETY: `argc` não é nulo.
        let requested = unsafe { *argc };
        if !argv.is_null() {
            let count = requested.min(args_vec.len());
            for (i, &arg_val) in args_vec.iter().take(count).enumerate() {
                let h = e.make_handle(arg_val);
                // SAFETY: `argv` tem espaço para `requested` elementos.
                unsafe { *argv.add(i) = h };
            }
            for i in count..requested {
                let h = e.make_handle(Value::UNDEFINED);
                // SAFETY: preenche argumentos faltantes com `undefined`.
                unsafe { *argv.add(i) = h };
            }
        }
        // SAFETY: escreve a contagem real de argumentos recebidos.
        unsafe { *argc = args_vec.len() };
    }
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_call_function(
    env: napi_env,
    recv: napi_value,
    func: napi_value,
    argc: usize,
    argv: *const napi_value,
    result: *mut napi_value,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let (Some(this_val), Some(fn_val)) = (e.get_value(recv), e.get_value(func)) else {
        return napi_status::napi_invalid_arg;
    };
    let mut call_args = Vec::with_capacity(argc);
    if argc > 0 && !argv.is_null() {
        // SAFETY: `argv` tem `argc` elementos válidos.
        let slice = unsafe { std::slice::from_raw_parts(argv, argc) };
        for &h in slice {
            call_args.push(e.get_value(h).unwrap_or(Value::UNDEFINED));
        }
    }
    match e.ctx.call(fn_val, this_val, &call_args) {
        Ok(val) => {
            if !result.is_null() {
                let h = e.make_handle(val);
                // SAFETY: `result` não é nulo.
                unsafe { *result = h };
            }
            napi_status::napi_ok
        }
        Err(err) => {
            if let Ok(err_val) = e.ctx.host_mut().intern_utf8(&err.to_string()) {
                e.pending_exception = Some(err_val);
            }
            napi_status::napi_pending_exception
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_error(
    env: napi_env,
    _code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    // SAFETY: delega para helper de criação de erro.
    unsafe { create_error_kind(env, "Error", msg, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_type_error(
    env: napi_env,
    _code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    // SAFETY: delega para helper de criação de erro.
    unsafe { create_error_kind(env, "TypeError", msg, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_range_error(
    env: napi_env,
    _code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    // SAFETY: delega para helper de criação de erro.
    unsafe { create_error_kind(env, "RangeError", msg, result) }
}

unsafe fn create_error_kind(
    env: napi_env,
    ctor_name: &str,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let msg_val = e.get_value(msg).unwrap_or(Value::UNDEFINED);
    let Ok(ctor) = e.ctx.get_global(ctor_name) else {
        return napi_status::napi_generic_failure;
    };
    let Ok(err_obj) = e.ctx.host_mut().construct(ctor, &[msg_val], ctor) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(err_obj);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_throw(env: napi_env, error: napi_value) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(val) = e.get_value(error) else {
        return napi_status::napi_invalid_arg;
    };
    e.pending_exception = Some(val);
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_throw_error(
    env: napi_env,
    _code: *const i8,
    msg: *const i8,
) -> napi_status {
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let text = (unsafe { read_utf8(msg, NAPI_AUTO_LENGTH) }).unwrap_or_default();
    let Ok(s) = e.ctx.host_mut().intern_utf8(&text) else {
        return napi_status::napi_generic_failure;
    };
    let mut err_h = std::ptr::null_mut();
    let msg_h = e.make_handle(s);
    // SAFETY: ponteiros locais válidos.
    let st = unsafe { napi_create_error(env, std::ptr::null_mut(), msg_h, &mut err_h) };
    if st != napi_status::napi_ok {
        return st;
    }
    // SAFETY: `err_h` foi criado com sucesso.
    unsafe { napi_throw(env, err_h) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_exception_pending(
    env: napi_env,
    result: *mut bool,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    // SAFETY: `result` não é nulo.
    unsafe { *result = e.pending_exception.is_some() };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_get_and_clear_last_exception(
    env: napi_env,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let val = e.pending_exception.take().unwrap_or(Value::UNDEFINED);
    let h = e.make_handle(val);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_arraybuffer(
    env: napi_env,
    byte_length: usize,
    data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Ok(ctor) = e.ctx.get_global("ArrayBuffer") else {
        return napi_status::napi_generic_failure;
    };
    let Ok(ab) = e
        .ctx
        .host_mut()
        .construct(ctor, &[Value::from_f64(byte_length as f64)], ctor)
    else {
        return napi_status::napi_generic_failure;
    };
    if !data.is_null() {
        // SAFETY: `data` não é nulo; escreve ponteiro nulo caso buffer esteja vazio.
        unsafe { *data = std::ptr::null_mut() };
    }
    let h = e.make_handle(ab);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_is_typedarray(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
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
    let Ok(ab_ctor) = e.ctx.get_global("ArrayBuffer") else {
        return napi_status::napi_generic_failure;
    };
    let is_view = e
        .ctx
        .host_mut()
        .get_property(ab_ctor, &PropertyKey::from_utf8("isView"))
        .and_then(|f| e.ctx.host_mut().call(f, ab_ctor, &[val]))
        .map(|v| v == Value::TRUE)
        .unwrap_or(false);
    // SAFETY: `result` não é nulo.
    unsafe { *result = is_view };
    napi_status::napi_ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_create_typedarray(
    env: napi_env,
    ta_type: napi_typedarray_type,
    length: usize,
    arraybuffer: napi_value,
    byte_offset: usize,
    result: *mut napi_value,
) -> napi_status {
    if result.is_null() {
        return napi_status::napi_invalid_arg;
    }
    let Ok(e) = (unsafe { env_mut(env) }) else {
        return napi_status::napi_invalid_arg;
    };
    let Some(ab) = e.get_value(arraybuffer) else {
        return napi_status::napi_invalid_arg;
    };
    let name = match ta_type {
        napi_typedarray_type::napi_int8_array => "Int8Array",
        napi_typedarray_type::napi_uint8_array => "Uint8Array",
        napi_typedarray_type::napi_uint8_clamped_array => "Uint8ClampedArray",
        napi_typedarray_type::napi_int16_array => "Int16Array",
        napi_typedarray_type::napi_uint16_array => "Uint16Array",
        napi_typedarray_type::napi_int32_array => "Int32Array",
        napi_typedarray_type::napi_uint32_array => "Uint32Array",
        napi_typedarray_type::napi_float32_array => "Float32Array",
        napi_typedarray_type::napi_float64_array => "Float64Array",
        _ => return napi_status::napi_invalid_arg,
    };
    let Ok(ctor) = e.ctx.get_global(name) else {
        return napi_status::napi_generic_failure;
    };
    let Ok(ta) = e.ctx.host_mut().construct(
        ctor,
        &[
            ab,
            Value::from_f64(byte_offset as f64),
            Value::from_f64(length as f64),
        ],
        ctor,
    ) else {
        return napi_status::napi_generic_failure;
    };
    let h = e.make_handle(ta);
    // SAFETY: `result` não é nulo.
    unsafe { *result = h };
    napi_status::napi_ok
}
