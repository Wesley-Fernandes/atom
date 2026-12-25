use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use atom_vm::VmContext;

use crate::env::NapiEnv;
use crate::loader::{init_in_process_module, load_node_addon, resolve_napi_symbol};
use crate::scopes::{
    napi_add_finalizer, napi_call_threadsafe_function, napi_close_escapable_handle_scope,
    napi_close_handle_scope, napi_create_async_work, napi_create_reference,
    napi_create_threadsafe_function, napi_define_properties, napi_delete_reference,
    napi_escape_handle, napi_get_instance_data, napi_get_node_version, napi_get_reference_value,
    napi_get_version, napi_open_escapable_handle_scope, napi_open_handle_scope,
    napi_queue_async_work, napi_reference_ref, napi_reference_unref, napi_set_instance_data,
    napi_unwrap, napi_wrap,
};
use crate::types::{
    NAPI_AUTO_LENGTH, napi_async_work, napi_callback_info, napi_env, napi_module,
    napi_property_descriptor, napi_ref, napi_status, napi_threadsafe_function,
    napi_threadsafe_function_call_mode, napi_value, napi_valuetype,
};
use crate::values::{
    install_napi_dispatcher, napi_create_array, napi_create_function, napi_create_int32,
    napi_create_object, napi_create_string_utf8, napi_get_cb_info, napi_get_named_property,
    napi_get_value_int32, napi_set_element, napi_set_named_property, napi_typeof,
};

unsafe extern "C" fn add_two_cb(env: napi_env, info: napi_callback_info) -> napi_value {
    let mut argc = 2usize;
    let mut argv = [std::ptr::null_mut(); 2];
    // SAFETY: `argv` tem 2 slots e `argc` = 2.
    unsafe {
        napi_get_cb_info(
            env,
            info,
            &mut argc,
            argv.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    let (mut a, mut b) = (0i32, 0i32);
    // SAFETY: `a` e `b` são locais válidos.
    unsafe {
        napi_get_value_int32(env, argv[0], &mut a);
        napi_get_value_int32(env, argv[1], &mut b);
    }
    let mut res = std::ptr::null_mut();
    // SAFETY: `res` é local válida.
    unsafe { napi_create_int32(env, a + b, &mut res) };
    res
}

unsafe extern "C" fn test_addon_init(env: napi_env, exports: napi_value) -> napi_value {
    let mut fn_val = std::ptr::null_mut();
    let name = c"add".as_ptr();
    // SAFETY: ponteiros locais e string NUL válidos.
    unsafe {
        napi_create_function(
            env,
            name,
            NAPI_AUTO_LENGTH,
            Some(add_two_cb),
            std::ptr::null_mut(),
            &mut fn_val,
        );
        napi_set_named_property(env, exports, name, fn_val);
    }
    exports
}

#[test]
fn na01_na02_addon_load_values_objects_functions() {
    // NA-01: tabela delay-load e rejeição segura de .node inválido
    assert!(resolve_napi_symbol("napi_module_register").is_some());
    assert!(resolve_napi_symbol("napi_create_int32").is_some());

    let ctx = VmContext::new().unwrap();
    let mut env = NapiEnv::new(ctx);
    install_napi_dispatcher(&mut env).unwrap();

    let bad_path = std::env::temp_dir().join("non_existent_addon.node");
    assert!(load_node_addon(&mut env, &bad_path).is_err());

    let invalid_file = std::env::temp_dir().join("invalid_magic.node");
    std::fs::write(&invalid_file, b"NOT_A_PE_DLL").unwrap();
    assert!(load_node_addon(&mut env, &invalid_file).is_err());
    let _ = std::fs::remove_file(&invalid_file);

    // NA-02: addon em processo exporta função `add` e executa via JS
    let mod_name = c"test_addon".as_ptr();
    let mut module = napi_module {
        nm_version: 1,
        nm_flags: 0,
        nm_filename: mod_name,
        nm_register_func: Some(test_addon_init),
        nm_modname: mod_name,
        nm_priv: std::ptr::null_mut(),
        reserved: [std::ptr::null_mut(); 4],
    };
    let exports = init_in_process_module(&mut env, &mut module).unwrap();
    env.ctx.set_global("addon", exports).unwrap();
    let sum = env.ctx.eval_expression("addon.add(17, 25)").unwrap();
    assert_eq!(sum.as_f64().unwrap(), 42.0);

    // NA-02: objetos, arrays, strings e typeof
    let env_ptr: napi_env = &mut *env;
    unsafe {
        let mut obj = std::ptr::null_mut();
        let mut arr = std::ptr::null_mut();
        let mut s = std::ptr::null_mut();
        let mut ty = napi_valuetype::napi_undefined;
        assert_eq!(napi_create_object(env_ptr, &mut obj), napi_status::napi_ok);
        assert_eq!(napi_create_array(env_ptr, &mut arr), napi_status::napi_ok);
        assert_eq!(
            napi_create_string_utf8(env_ptr, c"atom".as_ptr(), NAPI_AUTO_LENGTH, &mut s),
            napi_status::napi_ok
        );
        assert_eq!(napi_typeof(env_ptr, s, &mut ty), napi_status::napi_ok);
        assert_eq!(ty, napi_valuetype::napi_string);
        assert_eq!(napi_set_element(env_ptr, arr, 0, s), napi_status::napi_ok);
        assert_eq!(
            napi_set_named_property(env_ptr, obj, c"items".as_ptr(), arr),
            napi_status::napi_ok
        );
        let mut got_arr = std::ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env_ptr, obj, c"items".as_ptr(), &mut got_arr),
            napi_status::napi_ok
        );
        assert!(env.get_value(got_arr).is_some());
    }
}

static FINALIZE_COUNT: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn count_finalizer(_env: napi_env, data: *mut c_void, _hint: *mut c_void) {
    FINALIZE_COUNT.fetch_add(data as usize, Ordering::SeqCst);
}

#[test]
fn na03_refs_finalizers_and_handle_scopes() {
    let ctx = VmContext::new().unwrap();
    let mut env = NapiEnv::new(ctx);
    let env_ptr: napi_env = &mut *env;

    FINALIZE_COUNT.store(0, Ordering::SeqCst);

    unsafe {
        let mut esc_scope = std::ptr::null_mut();
        assert_eq!(
            napi_open_escapable_handle_scope(env_ptr, &mut esc_scope),
            napi_status::napi_ok
        );
        let mut inner_scope = std::ptr::null_mut();
        assert_eq!(
            napi_open_handle_scope(env_ptr, &mut inner_scope),
            napi_status::napi_ok
        );
        let mut obj = std::ptr::null_mut();
        assert_eq!(napi_create_object(env_ptr, &mut obj), napi_status::napi_ok);
        let mut r: napi_ref = std::ptr::null_mut();
        assert_eq!(
            napi_create_reference(env_ptr, obj, 1, &mut r),
            napi_status::napi_ok
        );
        let mut rc = 0u32;
        assert_eq!(
            napi_reference_ref(env_ptr, r, &mut rc),
            napi_status::napi_ok
        );
        assert_eq!(rc, 2);
        assert_eq!(
            napi_reference_unref(env_ptr, r, &mut rc),
            napi_status::napi_ok
        );
        assert_eq!(rc, 1);

        assert_eq!(
            napi_wrap(
                env_ptr,
                obj,
                10 as *mut c_void,
                Some(count_finalizer),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            napi_status::napi_ok
        );
        let mut unwrapped = std::ptr::null_mut();
        assert_eq!(
            napi_unwrap(env_ptr, obj, &mut unwrapped),
            napi_status::napi_ok
        );
        assert_eq!(unwrapped as usize, 10);

        assert_eq!(
            napi_add_finalizer(
                env_ptr,
                obj,
                5 as *mut c_void,
                Some(count_finalizer),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            napi_status::napi_ok
        );

        assert_eq!(
            napi_close_handle_scope(env_ptr, inner_scope),
            napi_status::napi_ok
        );

        let mut obj_esc = std::ptr::null_mut();
        assert_eq!(
            napi_create_object(env_ptr, &mut obj_esc),
            napi_status::napi_ok
        );
        let mut escaped = std::ptr::null_mut();
        assert_eq!(
            napi_escape_handle(env_ptr, esc_scope, obj_esc, &mut escaped),
            napi_status::napi_ok
        );
        assert_eq!(
            napi_close_escapable_handle_scope(env_ptr, esc_scope),
            napi_status::napi_ok
        );

        let mut resolved = std::ptr::null_mut();
        assert_eq!(
            napi_get_reference_value(env_ptr, r, &mut resolved),
            napi_status::napi_ok
        );
        assert!(!resolved.is_null());
        assert_eq!(napi_delete_reference(env_ptr, r), napi_status::napi_ok);
    }

    drop(env);
    assert_eq!(FINALIZE_COUNT.load(Ordering::SeqCst), 15);
}

static WORK_SUM: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn async_exec(_env: napi_env, data: *mut c_void) {
    WORK_SUM.fetch_add(data as usize, Ordering::SeqCst);
}

unsafe extern "C" fn async_complete(_env: napi_env, status: napi_status, data: *mut c_void) {
    if status == napi_status::napi_ok {
        WORK_SUM.fetch_add((data as usize) * 2, Ordering::SeqCst);
    }
}

unsafe extern "C" fn tsfn_call_js(
    _env: napi_env,
    _js_cb: napi_value,
    _ctx: *mut c_void,
    data: *mut c_void,
) {
    WORK_SUM.fetch_add(data as usize, Ordering::SeqCst);
}

#[test]
fn na04_na05_async_work_tsfn_version_and_properties() {
    let ctx = VmContext::new().unwrap();
    let mut env = NapiEnv::new(ctx);
    let env_ptr: napi_env = &mut *env;

    WORK_SUM.store(0, Ordering::SeqCst);

    unsafe {
        let mut work: napi_async_work = std::ptr::null_mut();
        assert_eq!(
            napi_create_async_work(
                env_ptr,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                Some(async_exec),
                Some(async_complete),
                7 as *mut c_void,
                &mut work,
            ),
            napi_status::napi_ok
        );
        assert_eq!(napi_queue_async_work(env_ptr, work), napi_status::napi_ok);

        let mut tsfn: napi_threadsafe_function = std::ptr::null_mut();
        assert_eq!(
            napi_create_threadsafe_function(
                env_ptr,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                1,
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
                Some(tsfn_call_js),
                &mut tsfn,
            ),
            napi_status::napi_ok
        );
        assert_eq!(
            napi_call_threadsafe_function(
                env_ptr,
                tsfn,
                100 as *mut c_void,
                napi_threadsafe_function_call_mode::napi_tsfn_nonblocking,
            ),
            napi_status::napi_ok
        );

        std::thread::sleep(Duration::from_millis(50));
        env.pump_async();
        assert_eq!(WORK_SUM.load(Ordering::SeqCst), 121);

        // NA-05: versão, instance data, define_properties
        let mut ver = 0u32;
        assert_eq!(napi_get_version(env_ptr, &mut ver), napi_status::napi_ok);
        assert_eq!(ver, 9);

        let mut node_ver = std::ptr::null();
        assert_eq!(
            napi_get_node_version(env_ptr, &mut node_ver),
            napi_status::napi_ok
        );
        assert_eq!((*node_ver).major, 26);
        assert_eq!(
            CStr::from_ptr((*node_ver).release).to_str().unwrap(),
            "node"
        );

        assert_eq!(
            napi_set_instance_data(env_ptr, 0x1234 as *mut c_void, None, std::ptr::null_mut()),
            napi_status::napi_ok
        );
        let mut got_data = std::ptr::null_mut();
        assert_eq!(
            napi_get_instance_data(env_ptr, &mut got_data),
            napi_status::napi_ok
        );
        assert_eq!(got_data as usize, 0x1234);

        let mut obj = std::ptr::null_mut();
        let mut val_h = std::ptr::null_mut();
        assert_eq!(napi_create_object(env_ptr, &mut obj), napi_status::napi_ok);
        assert_eq!(
            napi_create_int32(env_ptr, 77, &mut val_h),
            napi_status::napi_ok
        );
        let desc = napi_property_descriptor {
            utf8name: c"magic".as_ptr(),
            name: std::ptr::null_mut(),
            method: None,
            getter: None,
            setter: None,
            value: val_h,
            attributes: 0,
            data: std::ptr::null_mut(),
        };
        assert_eq!(
            napi_define_properties(env_ptr, obj, 1, &desc),
            napi_status::napi_ok
        );
    }
}
