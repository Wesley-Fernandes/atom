#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

static ATOM_EXE_BYTES: &[u8] = include_bytes!("../../target/release/atom.exe");
const VERSION: &str = env!("CARGO_PKG_VERSION");

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
const WS_THICKFRAME: u32 = 0x0004_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const BS_DEFPUSHBUTTON: u32 = 0x0001;
const BS_AUTOCHECKBOX: u32 = 0x0003;
const ES_READONLY: u32 = 0x0800;
const WM_DESTROY: u32 = 0x0002;
const WM_COMMAND: u32 = 0x0111;
const WM_CREATE: u32 = 0x0001;
const WM_SETFONT: u32 = 0x0030;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: usize = 1;
const SW_SHOW: i32 = 5;
const CW_USEDEFAULT: i32 = -2147483648;
const MB_ICONINFORMATION: u32 = 0x40;
const MB_ICONERROR: u32 = 0x10;

const HKEY_CURRENT_USER: isize = -2147483647;
const KEY_READ: u32 = 0x20019;
const KEY_WRITE: u32 = 0x20006;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const HWND_BROADCAST: *mut c_void = 0xFFFF as *mut c_void;
const WM_SETTINGCHANGE: u32 = 0x001A;
const SMTO_ABORTIFHUNG: u32 = 0x0002;

const ID_INSTALL: usize = 101;
const ID_UNINSTALL: usize = 102;
const ID_CLOSE: usize = 103;
const ID_PATH_CHECK: usize = 104;

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

#[repr(C)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt_x: i32,
    pt_y: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: *mut c_void,
        h_menu: *mut c_void,
        h_instance: *mut c_void,
        lp_param: *mut c_void,
    ) -> *mut c_void;
    fn ShowWindow(h_wnd: *mut c_void, n_cmd_show: i32) -> i32;
    fn UpdateWindow(h_wnd: *mut c_void) -> i32;
    fn GetMessageW(lp_msg: *mut Msg, h_wnd: *mut c_void, min: u32, max: u32) -> i32;
    fn TranslateMessage(lp_msg: *const Msg) -> i32;
    fn DispatchMessageW(lp_msg: *const Msg) -> isize;
    fn DefWindowProcW(h_wnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn PostQuitMessage(n_exit_code: i32);
    fn SendMessageW(h_wnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn SetWindowTextW(h_wnd: *mut c_void, lp_string: *const u16) -> i32;
    fn MessageBoxW(h_wnd: *mut c_void, text: *const u16, caption: *const u16, u_type: u32) -> i32;
    fn LoadCursorW(h_instance: *mut c_void, lp_cursor_name: usize) -> *mut c_void;
    fn SendMessageTimeoutW(
        h_wnd: *mut c_void,
        msg: u32,
        w_param: usize,
        l_param: isize,
        fu_flags: u32,
        u_timeout: u32,
        lpdw_result: *mut usize,
    ) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetStockObject(i: i32) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        h_key: isize,
        lp_sub_key: *const u16,
        reserved: u32,
        lp_class: *mut u16,
        dw_options: u32,
        sam_desired: u32,
        lp_security_attributes: *mut c_void,
        phk_result: *mut isize,
        lpdw_disposition: *mut u32,
    ) -> i32;
    fn RegOpenKeyExW(
        h_key: isize,
        lp_sub_key: *const u16,
        ul_options: u32,
        sam_desired: u32,
        phk_result: *mut isize,
    ) -> i32;
    fn RegQueryValueExW(
        h_key: isize,
        lp_value_name: *const u16,
        lp_reserved: *mut u32,
        lp_type: *mut u32,
        lp_data: *mut u8,
        lpcb_data: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        h_key: isize,
        lp_value_name: *const u16,
        reserved: u32,
        dw_type: u32,
        lp_data: *const u8,
        cb_data: u32,
    ) -> i32;
    fn RegDeleteTreeW(h_key: isize, lp_sub_key: *const u16) -> i32;
    fn RegCloseKey(h_key: isize) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn default_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData\\Local")))
        .unwrap_or_else(|| PathBuf::from("C:\\atom"));
    base.join("Programs").join("atom").join("bin")
}

fn reg_read_user_path() -> String {
    let subkey = wide("Environment");
    let val_name = wide("Path");
    let mut hkey: isize = 0;
    // SAFETY: ponteiros válidos para `Environment` em `HKCU`.
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if rc != 0 {
        return String::new();
    }
    let mut size: u32 = 0;
    let mut ty: u32 = 0;
    // SAFETY: consulta tamanho do buffer.
    let rc2 = unsafe {
        RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut ty,
            null_mut(),
            &mut size,
        )
    };
    if rc2 != 0 || size == 0 {
        unsafe { RegCloseKey(hkey) };
        return String::new();
    }
    let mut buf = vec![0u16; (size as usize) / 2 + 1];
    let rc3 = unsafe {
        RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut size,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if rc3 != 0 {
        return String::new();
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn reg_write_user_path(new_path: &str) -> Result<(), String> {
    let subkey = wide("Environment");
    let val_name = wide("Path");
    let mut hkey: isize = 0;
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null_mut(),
            0,
            KEY_WRITE,
            null_mut(),
            &mut hkey,
            null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!("RegCreateKeyExW falhou ({rc})"));
    }
    let w = wide(new_path);
    let rc2 = unsafe {
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_EXPAND_SZ,
            w.as_ptr() as *const u8,
            (w.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if rc2 != 0 {
        return Err(format!("RegSetValueExW falhou ({rc2})"));
    }
    let env_w = wide("Environment");
    let mut res = 0usize;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env_w.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut res,
        );
    }
    Ok(())
}

fn register_uninstall_entry(install_dir: &Path) {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ATOM");
    let mut hkey: isize = 0;
    if unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null_mut(),
            0,
            KEY_WRITE,
            null_mut(),
            &mut hkey,
            null_mut(),
        )
    } != 0
    {
        return;
    }
    let set_sz = |name: &str, value: &str| {
        let wn = wide(name);
        let wv = wide(value);
        unsafe {
            RegSetValueExW(
                hkey,
                wn.as_ptr(),
                0,
                REG_SZ,
                wv.as_ptr() as *const u8,
                (wv.len() * 2) as u32,
            );
        }
    };
    let exe_path = install_dir.join("atom.exe");
    set_sz("DisplayName", "ATOM JavaScript/TypeScript Runtime");
    set_sz("DisplayVersion", VERSION);
    set_sz("Publisher", "ATOM");
    set_sz("InstallLocation", &install_dir.to_string_lossy());
    set_sz("DisplayIcon", &exe_path.to_string_lossy());
    unsafe { RegCloseKey(hkey) };
}

fn cleanup_legacy_installs(current_dir: &Path) -> Vec<String> {
    let cur = reg_read_user_path();
    let legacy_dir = std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join(".atom").join("bin"));

    let mut kept: Vec<String> = Vec::new();
    for entry in cur.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let entry_path = PathBuf::from(entry);
        let is_current = entry_path
            .to_string_lossy()
            .eq_ignore_ascii_case(&current_dir.to_string_lossy());
        if is_current {
            kept.push(entry.to_string());
            continue;
        }
        let is_legacy = legacy_dir.as_ref().is_some_and(|l| {
            entry_path
                .to_string_lossy()
                .eq_ignore_ascii_case(&l.to_string_lossy())
        });
        let old_exe = entry_path.join("atom.exe");
        if is_legacy || old_exe.is_file() {
            let _ = std::fs::remove_file(&old_exe);
            continue;
        }
        kept.push(entry.to_string());
    }

    if let Some(l) = legacy_dir {
        let legacy_exe = l.join("atom.exe");
        if legacy_exe.is_file() {
            let _ = std::fs::remove_file(&legacy_exe);
        }
    }
    kept
}

fn do_install(add_to_path: bool) -> Result<PathBuf, String> {
    let dir = default_install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Falha ao criar pasta: {e}"))?;
    let mut parts = cleanup_legacy_installs(&dir);

    let exe = dir.join("atom.exe");
    std::fs::write(&exe, ATOM_EXE_BYTES).map_err(|e| {
        format!("Falha ao gravar atom.exe (feche qualquer terminal usando atom): {e}")
    })?;
    if add_to_path {
        let dir_str = dir.to_string_lossy().to_string();
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(&dir_str)) {
            parts.push(dir_str);
        }
        reg_write_user_path(&parts.join(";"))?;
    } else {
        reg_write_user_path(&parts.join(";"))?;
    }
    register_uninstall_entry(&dir);
    Ok(exe)
}

fn do_uninstall() -> Result<(), String> {
    let dir = default_install_dir();
    let exe = dir.join("atom.exe");
    if exe.exists() {
        std::fs::remove_file(&exe).map_err(|e| format!("Falha ao remover atom.exe: {e}"))?;
    }
    let cur = reg_read_user_path();
    let dir_str = dir.to_string_lossy().to_string();
    let filtered: Vec<&str> = cur
        .split(';')
        .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case(&dir_str))
        .collect();
    reg_write_user_path(&filtered.join(";"))?;
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ATOM");
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr()) };
    Ok(())
}

static mut HWND_PATH_CHECK: *mut c_void = null_mut();
static mut HWND_STATUS: *mut c_void = null_mut();

unsafe extern "system" fn wnd_proc(
    hwnd: *mut c_void,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    match msg {
        WM_CREATE => {
            let hinst = unsafe { GetModuleHandleW(null()) };
            let font = unsafe { GetStockObject(17) }; // DEFAULT_GUI_FONT
            let mk = |cls: &str, text: &str, style: u32, x: i32, y: i32, w: i32, h: i32, id: usize| {
                let c = wide(cls);
                let t = wide(text);
                let ctrl = unsafe {
                    CreateWindowExW(
                        0,
                        c.as_ptr(),
                        t.as_ptr(),
                        WS_CHILD | WS_VISIBLE | style,
                        x,
                        y,
                        w,
                        h,
                        hwnd,
                        id as *mut c_void,
                        hinst,
                        null_mut(),
                    )
                };
                unsafe { SendMessageW(ctrl, WM_SETFONT, font as usize, 1) };
                ctrl
            };

            mk(
                "STATIC",
                &format!("ATOM Runtime v{VERSION} - Instalador Windows x64"),
                0,
                20,
                16,
                440,
                22,
                0,
            );
            mk(
                "STATIC",
                "Instala o atom.exe embutido e configura o PATH para rodar 'atom arquivo.ts'.",
                0,
                20,
                42,
                440,
                20,
                0,
            );
            let dir_str = default_install_dir().to_string_lossy().to_string();
            mk("EDIT", &dir_str, ES_READONLY | 0x0080_0000, 20, 72, 440, 24, 0);
            let chk = mk(
                "BUTTON",
                "Adicionar ao PATH do usuario (recomendado)",
                BS_AUTOCHECKBOX,
                20,
                106,
                340,
                22,
                ID_PATH_CHECK,
            );
            unsafe {
                SendMessageW(chk, BM_SETCHECK, BST_CHECKED, 0);
                HWND_PATH_CHECK = chk;
                HWND_STATUS = mk("STATIC", "Pronto para instalar.", 0, 20, 140, 440, 22, 0);
            }
            mk("BUTTON", "Instalar ATOM", BS_DEFPUSHBUTTON, 20, 178, 140, 32, ID_INSTALL);
            mk("BUTTON", "Desinstalar", 0, 172, 178, 110, 32, ID_UNINSTALL);
            mk("BUTTON", "Fechar", 0, 370, 178, 90, 32, ID_CLOSE);
            0
        }
        WM_COMMAND => {
            let id = w_param & 0xFFFF;
            match id {
                ID_INSTALL => {
                    let checked = unsafe { SendMessageW(HWND_PATH_CHECK, BM_GETCHECK, 0, 0) }
                        == BST_CHECKED as isize;
                    match do_install(checked) {
                        Ok(exe) => {
                            let msg_txt = format!("Instalado em {}", exe.display());
                            let w_status = wide(&msg_txt);
                            unsafe { SetWindowTextW(HWND_STATUS, w_status.as_ptr()) };
                            let title = wide("ATOM Instalador");
                            let body = wide(&format!(
                                "ATOM v{VERSION} instalado com sucesso!\n\nLocal: {}\n\nAbra um novo terminal e digite: atom arquivo.ts",
                                exe.display()
                            ));
                            unsafe { MessageBoxW(hwnd, body.as_ptr(), title.as_ptr(), MB_ICONINFORMATION) };
                        }
                        Err(err) => {
                            let title = wide("Erro na instalacao");
                            let body = wide(&err);
                            unsafe { MessageBoxW(hwnd, body.as_ptr(), title.as_ptr(), MB_ICONERROR) };
                        }
                    }
                }
                ID_UNINSTALL => match do_uninstall() {
                    Ok(()) => {
                        let w_status = wide("ATOM desinstalado.");
                        unsafe { SetWindowTextW(HWND_STATUS, w_status.as_ptr()) };
                        let title = wide("ATOM Instalador");
                        let body = wide("ATOM removido do sistema.");
                        unsafe { MessageBoxW(hwnd, body.as_ptr(), title.as_ptr(), MB_ICONINFORMATION) };
                    }
                    Err(err) => {
                        let title = wide("Erro");
                        let body = wide(&err);
                        unsafe { MessageBoxW(hwnd, body.as_ptr(), title.as_ptr(), MB_ICONERROR) };
                    }
                },
                ID_CLOSE => unsafe { PostQuitMessage(0) },
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("/S") || a == "--silent") {
        let _ = do_install(true);
        return;
    }
    if args.iter().any(|a| a.eq_ignore_ascii_case("/uninstall")) {
        let _ = do_uninstall();
        return;
    }

    let hinst = unsafe { GetModuleHandleW(null()) };
    let cls_name = wide("AtomSetupWnd");
    let wnd_title = wide(&format!("ATOM v{VERSION} - Instalador"));
    let wc = WndClassExW {
        cb_size: std::mem::size_of::<WndClassExW>() as u32,
        style: 0,
        lpfn_wnd_proc: Some(wnd_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: hinst,
        h_icon: null_mut(),
        h_cursor: unsafe { LoadCursorW(null_mut(), 32512) },
        hbr_background: 16 as *mut c_void, // COLOR_BTNFACE + 1
        lpsz_menu_name: null(),
        lpsz_class_name: cls_name.as_ptr(),
        h_icon_sm: null_mut(),
    };
    unsafe { RegisterClassExW(&wc) };

    let style = WS_OVERLAPPEDWINDOW & !(WS_MAXIMIZEBOX | WS_THICKFRAME);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls_name.as_ptr(),
            wnd_title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            500,
            265,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
    }
    let mut msg = Msg {
        hwnd: null_mut(),
        message: 0,
        w_param: 0,
        l_param: 0,
        time: 0,
        pt_x: 0,
        pt_y: 0,
    };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
