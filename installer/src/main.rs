#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

static ATOM_EXE_BYTES: &[u8] = include_bytes!("../../target/release/atom.exe");
const VERSION: &str = env!("CARGO_PKG_VERSION");

// ── Paleta ──────────────────────────────────────────────────────────────────
const C_BG: u32 = 0x0014_0E0A; // #0A0E14 carvao escuro
const C_CARD: u32 = 0x0022_1811; // #111822 ardosia escura
const C_BORDER: u32 = 0x003E_2E22; // #222E3E grafite frio
const C_CYAN: u32 = 0x00F8_BD38; // #38BDF8 ciano neon
const C_ORANGE: u32 = 0x0016_73F9; // #F97316 laranja Rust
const C_TEXT: u32 = 0x00F9_F5F1; // #F1F5F9 branco gelo
const C_MUTED: u32 = 0x00B8_A394; // #94A3B8 cinza azulado
const C_WHITE: u32 = 0x00FF_FFFF;
const C_ORANGE_HOVER: u32 = 0x003C_92FB; // #FB923C
const C_ORANGE_PRESS: u32 = 0x000C_58EA; // #EA580C
const C_HOVER_BG: u32 = 0x002E_2116; // #16212E
const C_PRESS_BG: u32 = 0x001C_130D; // #0D131C
const C_DISABLED_BG: u32 = 0x0020_1A13; // #131A20
const C_DISABLED_FG: u32 = 0x0080_6B5B; // #5B6B80
const C_RED: u32 = 0x0071_71F8; // #F87171

// ── Estilos Win32 ───────────────────────────────────────────────────────────
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
const WS_THICKFRAME: u32 = 0x0004_0000;
const WM_DESTROY: u32 = 0x0002;
const WM_CREATE: u32 = 0x0001;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_SETICON: u32 = 0x0080;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const SW_SHOW: i32 = 5;
const CW_USEDEFAULT: i32 = -2147483648;

const HKEY_CURRENT_USER: isize = -2147483647;
const KEY_READ: u32 = 0x20019;
const KEY_WRITE: u32 = 0x20006;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const HWND_BROADCAST: *mut c_void = 0xFFFF as *mut c_void;
const WM_SETTINGCHANGE: u32 = 0x001A;
const SMTO_ABORTIFHUNG: u32 = 0x0002;

// ── Texto / GDI ─────────────────────────────────────────────────────────────
const DT_LEFT: u32 = 0x0000;
const DT_CENTER: u32 = 0x0001;
const DT_RIGHT: u32 = 0x0002;
const DT_VCENTER: u32 = 0x0004;
const DT_WORDBREAK: u32 = 0x0010;
const DT_SINGLELINE: u32 = 0x0020;
const DT_NOPREFIX: u32 = 0x0800;
const DT_END_ELLIPSIS: u32 = 0x8000;
const TRANSPARENT: i32 = 1;
const FW_NORMAL: i32 = 400;
const FW_SEMIBOLD: i32 = 600;
const FW_BOLD: i32 = 700;
const DEFAULT_CHARSET: u32 = 1;
const CLEARTYPE_QUALITY: u32 = 5;
const SRCCOPY: u32 = 0x00CC_0020;
const DI_NORMAL: u32 = 0x0003;
const IMAGE_ICON: u32 = 1;
const TME_LEAVE: u32 = 0x0000_0002;
const IDC_ARROW: usize = 32512;
const IDC_HAND: usize = 32649;
const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
const BIF_EDITBOX: u32 = 0x0010;
const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
const BFFM_INITIALIZED: u32 = 1;
const BFFM_SETSELECTIONW: u32 = 0x0400 + 103;
const COINIT_APARTMENTTHREADED: u32 = 0x2;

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

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Rect {
    fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    fn inset(&self, by: i32) -> Self {
        Self::new(self.left + by, self.top + by, self.right - by, self.bottom - by)
    }
}

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct PaintStruct {
    hdc: *mut c_void,
    f_erase: i32,
    rc_paint: Rect,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct TrackMouseEvent {
    cb_size: u32,
    dw_flags: u32,
    hwnd_track: *mut c_void,
    dw_hover_time: u32,
}

#[repr(C)]
struct BrowseInfoW {
    hwnd_owner: *mut c_void,
    pidl_root: *mut c_void,
    psz_display_name: *mut u16,
    lpsz_title: *const u16,
    ul_flags: u32,
    lpfn: Option<unsafe extern "system" fn(*mut c_void, u32, isize, isize) -> i32>,
    l_param: isize,
    i_image: i32,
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
    fn SendMessageTimeoutW(
        h_wnd: *mut c_void,
        msg: u32,
        w_param: usize,
        l_param: isize,
        fu_flags: u32,
        u_timeout: u32,
        lpdw_result: *mut usize,
    ) -> isize;
    fn LoadCursorW(h_instance: *mut c_void, lp_cursor_name: usize) -> *mut c_void;
    fn LoadIconW(h_instance: *mut c_void, lp_icon_name: *const u16) -> *mut c_void;
    fn LoadImageW(
        h_instance: *mut c_void,
        name: *const u16,
        ty: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> *mut c_void;
    fn DrawIconEx(
        hdc: *mut c_void,
        x: i32,
        y: i32,
        hicon: *mut c_void,
        cx: i32,
        cy: i32,
        step: u32,
        hbr_flicker: *mut c_void,
        flags: u32,
    ) -> i32;
    fn DestroyIcon(hicon: *mut c_void) -> i32;
    fn BeginPaint(h_wnd: *mut c_void, lp_paint: *mut PaintStruct) -> *mut c_void;
    fn EndPaint(h_wnd: *mut c_void, lp_paint: *const PaintStruct) -> i32;
    fn InvalidateRect(h_wnd: *mut c_void, lp_rect: *const Rect, b_erase: i32) -> i32;
    fn GetClientRect(h_wnd: *mut c_void, lp_rect: *mut Rect) -> i32;
    fn FillRect(hdc: *mut c_void, lprc: *const Rect, hbr: *mut c_void) -> i32;
    fn DrawTextW(
        hdc: *mut c_void,
        lpch_text: *const u16,
        cch_text: i32,
        lprc: *mut Rect,
        format: u32,
    ) -> i32;
    fn SetCapture(h_wnd: *mut c_void) -> *mut c_void;
    fn ReleaseCapture() -> i32;
    fn TrackMouseEvent(tme: *mut TrackMouseEvent) -> i32;
    fn GetCursorPos(lp_point: *mut Point) -> i32;
    fn ScreenToClient(h_wnd: *mut c_void, lp_point: *mut Point) -> i32;
    fn SetCursor(h_cursor: *mut c_void) -> *mut c_void;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn CreatePen(style: i32, width: i32, color: u32) -> *mut c_void;
    fn CreateFontW(
        c_height: i32,
        c_width: i32,
        c_escapement: i32,
        c_orientation: i32,
        c_weight: i32,
        b_italic: u32,
        b_underline: u32,
        b_strike_out: u32,
        i_char_set: u32,
        i_out_precision: u32,
        i_clip_precision: u32,
        i_quality: u32,
        i_pitch_and_family: u32,
        psz_face_name: *const u16,
    ) -> *mut c_void;
    fn DeleteObject(obj: *mut c_void) -> i32;
    fn SelectObject(hdc: *mut c_void, obj: *mut c_void) -> *mut c_void;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> *mut c_void;
    fn FillRgn(hdc: *mut c_void, hrgn: *mut c_void, hbr: *mut c_void) -> i32;
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn CreateCompatibleBitmap(hdc: *mut c_void, w: i32, h: i32) -> *mut c_void;
    fn BitBlt(
        hdc_dest: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        hdc_src: *mut c_void,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn MoveToEx(hdc: *mut c_void, x: i32, y: i32, pt: *mut Point) -> i32;
    fn LineTo(hdc: *mut c_void, x: i32, y: i32) -> i32;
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

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHBrowseForFolderW(lpbi: *mut BrowseInfoW) -> *mut c_void;
    fn SHGetPathFromIDListW(pidl: *mut c_void, psz_path: *mut u16) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(pv_reserved: *mut c_void, co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoTaskMemFree(pv: *mut c_void);
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut c_void,
        attr: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;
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

fn do_install(add_to_path: bool, dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Falha ao criar pasta: {e}"))?;
    let mut parts = cleanup_legacy_installs(dir);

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
    register_uninstall_entry(dir);
    Ok(exe)
}

fn do_uninstall(dir: &Path) -> Result<(), String> {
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

// ── Estado da UI ────────────────────────────────────────────────────────────
static mut HLOGO: *mut c_void = null_mut();
static mut F_TITLE: *mut c_void = null_mut();
static mut F_SUB: *mut c_void = null_mut();
static mut F_SMALL: *mut c_void = null_mut();
static mut F_SMALL_BOLD: *mut c_void = null_mut();
static mut F_BODY: *mut c_void = null_mut();
static mut F_BTN: *mut c_void = null_mut();
static mut CHECKED: bool = true;
static mut BUSY: bool = false;
static mut HOVER: u8 = 0;
static mut PRESSED: u8 = 0;
static mut TRACKING: bool = false;
static mut STATUS_KIND: u8 = 0;
static mut STATUS_LEN: usize = 0;
static mut STATUS_BUF: [u16; 512] = [0; 512];

fn set_status(text: &str, kind: u8) {
    unsafe {
        let base = &raw mut STATUS_BUF as *mut u16;
        let mut len = 0usize;
        for c in text.encode_utf16() {
            if len < 511 {
                *base.add(len) = c;
                len += 1;
            }
        }
        STATUS_LEN = len;
        STATUS_KIND = kind;
    }
}

fn status_text() -> Vec<u16> {
    let len = unsafe { STATUS_LEN };
    let base = &raw const STATUS_BUF as *const u16;
    (0..len).map(|i| unsafe { *base.add(i) }).collect()
}

static mut INSTALL_BUF: [u16; 512] = [0; 512];
static mut INSTALL_LEN: usize = 0;

fn set_install_dir(text: &str) {
    unsafe {
        let base = &raw mut INSTALL_BUF as *mut u16;
        let mut len = 0usize;
        for c in text.encode_utf16() {
            if len < 511 {
                *base.add(len) = c;
                len += 1;
            }
        }
        INSTALL_LEN = len;
    }
}

fn current_install_dir() -> String {
    let len = unsafe { INSTALL_LEN };
    let base = &raw const INSTALL_BUF as *const u16;
    let w: Vec<u16> = (0..len).map(|i| unsafe { *base.add(i) }).collect();
    String::from_utf16_lossy(&w)
}

fn install_dir_path() -> PathBuf {
    PathBuf::from(current_install_dir())
}

fn existing_ancestor(path: &Path) -> PathBuf {
    let mut cur = path.to_path_buf();
    loop {
        if cur.is_dir() {
            return cur;
        }
        match cur.parent() {
            Some(p) if !p.as_os_str().is_empty() => cur = p.to_path_buf(),
            _ => return path.to_path_buf(),
        }
    }
}

unsafe extern "system" fn browse_callback(hwnd: *mut c_void, msg: u32, _w: isize, l: isize) -> i32 {
    if msg == BFFM_INITIALIZED {
        unsafe { SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, l) };
    }
    0
}

fn pick_folder(hwnd: *mut c_void) {
    let cur = current_install_dir();
    let start = existing_ancestor(Path::new(&cur));
    let start_w = wide(&start.to_string_lossy());
    let title_w = wide("Escolha a pasta de instala\u{e7}\u{e3}o do ATOM");
    let mut buf = vec![0u16; 260];
    let mut bi = BrowseInfoW {
        hwnd_owner: hwnd,
        pidl_root: null_mut(),
        psz_display_name: buf.as_mut_ptr(),
        lpsz_title: title_w.as_ptr(),
        ul_flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        lpfn: Some(browse_callback),
        l_param: start_w.as_ptr() as isize,
        i_image: 0,
    };
    let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) };
    let pidl = unsafe { SHBrowseForFolderW(&mut bi) };
    if !pidl.is_null() {
        let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
        unsafe { CoTaskMemFree(pidl) };
        if ok != 0 {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let chosen = String::from_utf16_lossy(&buf[..end]);
            if !chosen.is_empty() && !chosen.eq_ignore_ascii_case(&cur) {
                set_install_dir(&chosen);
                set_status(
                    "Pasta de instala\u{e7}\u{e3}o atualizada. Clique em Instalar ATOM para continuar.",
                    0,
                );
            }
        }
    }
    if hr == 0 || hr == 1 {
        unsafe { CoUninitialize() };
    }
}

// Hits: 1 = instalar, 2 = desinstalar, 3 = fechar, 4 = checkbox, 5 = escolher pasta.
#[derive(Clone, Copy)]
struct Layout {
    card: Rect,
    field: Rect,
    pick: Rect,
    checkbox: Rect,
    install: Rect,
    uninstall: Rect,
    close: Rect,
}

fn get_layout(hwnd: *mut c_void) -> Layout {
    let mut rc = Rect::default();
    unsafe { GetClientRect(hwnd, &mut rc) };
    let (w, h) = (rc.right, rc.bottom);
    let pad = 28;
    let btn_y = h - pad - 42;
    let pick = Rect::new(w - pad - 22 - 118, 154, w - pad - 22, 182);
    Layout {
        card: Rect::new(pad, 116, w - pad, 238),
        field: Rect::new(pad + 22, 154, pick.left - 8, 182),
        pick,
        checkbox: Rect::new(pad + 12, 180, w - pad - 12, 218),
        install: Rect::new(pad, btn_y, pad + 160, btn_y + 42),
        uninstall: Rect::new(pad + 172, btn_y, pad + 172 + 126, btn_y + 42),
        close: Rect::new(w - pad - 104, btn_y, w - pad, btn_y + 42),
    }
}

fn hit_test(lay: &Layout, x: i32, y: i32) -> u8 {
    let busy = unsafe { BUSY };
    if lay.install.contains(x, y) {
        if busy { 0 } else { 1 }
    } else if lay.uninstall.contains(x, y) {
        if busy { 0 } else { 2 }
    } else if lay.close.contains(x, y) {
        3
    } else if lay.checkbox.contains(x, y) {
        4
    } else if lay.field.contains(x, y) || lay.pick.contains(x, y) {
        5
    } else {
        0
    }
}

// ── Helpers de desenho ──────────────────────────────────────────────────────
unsafe fn fill_rect(hdc: *mut c_void, rc: Rect, color: u32) {
    let br = CreateSolidBrush(color);
    FillRect(hdc, &rc, br);
    DeleteObject(br);
}

unsafe fn fill_round(hdc: *mut c_void, rc: Rect, radius: i32, color: u32) {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let r = radius
        .min((rc.right - rc.left) / 2)
        .min((rc.bottom - rc.top) / 2)
        .max(0);
    let hrgn = CreateRoundRectRgn(rc.left, rc.top, rc.right, rc.bottom, r, r);
    let br = CreateSolidBrush(color);
    let old = SelectObject(hdc, br);
    FillRgn(hdc, hrgn, br);
    SelectObject(hdc, old);
    DeleteObject(br);
    DeleteObject(hrgn);
}

unsafe fn top_round(hdc: *mut c_void, rc: Rect, radius: i32, fill: u32, border: u32) {
    fill_round(hdc, rc, radius, border);
    fill_round(hdc, rc.inset(1), (radius - 1).max(0), fill);
}

unsafe fn draw_text(
    hdc: *mut c_void,
    text: &str,
    font: *mut c_void,
    color: u32,
    mut rc: Rect,
    flags: u32,
) {
    SelectObject(hdc, font);
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT);
    let w: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(hdc, w.as_ptr(), w.len() as i32, &mut rc, flags);
}

#[derive(Clone, Copy, PartialEq)]
enum BtnStyle {
    Primary,
    Secondary,
    Ghost,
}

#[derive(Clone, Copy, PartialEq)]
enum BtnState {
    Normal,
    Hover,
    Pressed,
    Disabled,
}

unsafe fn draw_button(
    hdc: *mut c_void,
    rc: Rect,
    label: &str,
    style: BtnStyle,
    state: BtnState,
) {
    let radius = 10;
    let (bg, border, fg) = match state {
        BtnState::Disabled => (
            if style == BtnStyle::Primary { C_DISABLED_BG } else { C_CARD },
            C_BORDER,
            C_DISABLED_FG,
        ),
        BtnState::Hover => match style {
            BtnStyle::Primary => (C_ORANGE_HOVER, C_ORANGE_HOVER, C_WHITE),
            _ => (C_HOVER_BG, C_CYAN, C_TEXT),
        },
        BtnState::Pressed => match style {
            BtnStyle::Primary => (C_ORANGE_PRESS, C_ORANGE_PRESS, C_WHITE),
            _ => (C_PRESS_BG, C_CYAN, C_TEXT),
        },
        BtnState::Normal => match style {
            BtnStyle::Primary => (C_ORANGE, C_ORANGE, C_WHITE),
            BtnStyle::Secondary => (C_CARD, C_BORDER, C_TEXT),
            BtnStyle::Ghost => (C_BG, C_BORDER, C_MUTED),
        },
    };
    if bg == border {
        fill_round(hdc, rc, radius, bg);
    } else {
        top_round(hdc, rc, radius, bg, border);
    }
    draw_text(
        hdc,
        label,
        F_BTN,
        fg,
        rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

fn button_state(id: u8, style: BtnStyle) -> BtnState {
    unsafe {
        if PRESSED == id && HOVER == id {
            return BtnState::Pressed;
        }
        if HOVER == id {
            return BtnState::Hover;
        }
        if BUSY && (id == 1 || id == 2) && style == BtnStyle::Primary {
            return BtnState::Disabled;
        }
        BtnState::Normal
    }
}

unsafe fn paint(hwnd: *mut c_void, hdc: *mut c_void) {
    let lay = get_layout(hwnd);
    let mut rc = Rect::default();
    GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    if w <= 0 || h <= 0 {
        return;
    }

    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp);

    // Fundo
    fill_rect(mem, Rect::new(0, 0, w, h), C_BG);

    // Logo (recurso de icone, 60x60)
    if !HLOGO.is_null() {
        DrawIconEx(mem, 28, 22, HLOGO, 60, 60, 0, null_mut(), DI_NORMAL);
    }

    // Cabecalho
    draw_text(
        mem,
        "ATOM",
        F_TITLE,
        C_TEXT,
        Rect::new(104, 18, w - 130, 58),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem,
        "JavaScript / TypeScript Runtime",
        F_SUB,
        C_MUTED,
        Rect::new(105, 58, w - 130, 78),
        DT_LEFT | DT_SINGLELINE,
    );

    // Badge de versao + plataforma
    let badge = Rect::new(w - 28 - 84, 28, w - 28, 54);
    top_round(mem, badge, 6, C_CARD, C_BORDER);
    draw_text(
        mem,
        &format!("v{VERSION}"),
        F_SMALL_BOLD,
        C_CYAN,
        badge,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem,
        "Windows x64",
        F_SMALL,
        C_MUTED,
        Rect::new(w - 28 - 130, 58, w - 28, 76),
        DT_RIGHT | DT_SINGLELINE,
    );

    // Divisor
    fill_rect(mem, Rect::new(28, 98, w - 28, 99), C_BORDER);

    // Card de instalacao
    top_round(mem, lay.card, 12, C_CARD, C_BORDER);
    draw_text(
        mem,
        "PASTA DE INSTALA\u{c7}\u{c3}O",
        F_SMALL_BOLD,
        C_MUTED,
        Rect::new(lay.card.left + 22, lay.card.top + 16, lay.card.right - 22, lay.card.top + 34),
        DT_LEFT | DT_SINGLELINE,
    );
    let hover_dir = HOVER == 5;
    top_round(mem, lay.field, 6, C_BG, if hover_dir { C_CYAN } else { C_BORDER });
    let dir = current_install_dir();
    draw_text(
        mem,
        &dir,
        F_BODY,
        C_TEXT,
        Rect::new(lay.field.left + 10, lay.field.top, lay.field.right - 10, lay.field.bottom),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    top_round(
        mem,
        lay.pick,
        6,
        if hover_dir { C_HOVER_BG } else { C_BG },
        if hover_dir { C_CYAN } else { C_BORDER },
    );
    draw_text(
        mem,
        "Escolher pasta",
        F_SMALL_BOLD,
        C_CYAN,
        lay.pick,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // Checkbox customizado
    let bx = lay.card.left + 22;
    let by = lay.card.top + 76;
    let box_rc = Rect::new(bx, by, bx + 18, by + 18);
    let checked = CHECKED;
    let hover_chk = HOVER == 4;
    if checked {
        fill_round(mem, box_rc, 4, C_CYAN);
        let pen = CreatePen(0, 2, C_BG);
        let old_pen = SelectObject(mem, pen);
        MoveToEx(mem, bx + 4, by + 9, null_mut());
        LineTo(mem, bx + 8, by + 13);
        LineTo(mem, bx + 14, by + 5);
        SelectObject(mem, old_pen);
        DeleteObject(pen);
    } else {
        top_round(mem, box_rc, 4, C_CARD, if hover_chk { C_MUTED } else { C_BORDER });
    }
    draw_text(
        mem,
        "Adicionar ao PATH do usu\u{e1}rio (recomendado)",
        F_BODY,
        C_TEXT,
        Rect::new(bx + 28, by - 2, lay.card.right - 22, by + 20),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    // Status
    let status_color = match STATUS_KIND {
        1 => C_CYAN,
        2 => C_RED,
        _ => C_MUTED,
    };
    SelectObject(mem, F_BODY);
    SetTextColor(mem, status_color);
    SetBkMode(mem, TRANSPARENT);
    let status = status_text();
    let mut status_rc = Rect::new(28, 254, w - 28, 316);
    DrawTextW(
        mem,
        status.as_ptr(),
        status.len() as i32,
        &mut status_rc,
        DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
    );

    // Botoes
    draw_button(
        mem,
        lay.install,
        "Instalar ATOM",
        BtnStyle::Primary,
        button_state(1, BtnStyle::Primary),
    );
    draw_button(
        mem,
        lay.uninstall,
        "Desinstalar",
        BtnStyle::Secondary,
        if BUSY { BtnState::Disabled } else { button_state(2, BtnStyle::Secondary) },
    );
    draw_button(
        mem,
        lay.close,
        "Fechar",
        BtnStyle::Ghost,
        button_state(3, BtnStyle::Ghost),
    );

    BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    DeleteObject(bmp);
    DeleteDC(mem);
}

fn invalidate(hwnd: *mut c_void) {
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

fn run_install(hwnd: *mut c_void) {
    if unsafe { BUSY } {
        return;
    }
    let add_to_path = unsafe { CHECKED };
    unsafe { BUSY = true };
    set_status("Instalando ATOM...", 0);
    invalidate(hwnd);
    unsafe { UpdateWindow(hwnd) };

    match do_install(add_to_path, &install_dir_path()) {
        Ok(exe) => {
            let msg = format!(
                "ATOM v{VERSION} instalado com sucesso em {}.\r\nAbra um novo terminal e digite: atom arquivo.ts",
                exe.display()
            );
            set_status(&msg, 1);
        }
        Err(err) => set_status(&format!("Erro na instala\u{e7}\u{e3}o: {err}"), 2),
    }
    unsafe {
        BUSY = false;
        HOVER = 0;
        PRESSED = 0;
    }
    invalidate(hwnd);
}

fn run_uninstall(hwnd: *mut c_void) {
    if unsafe { BUSY } {
        return;
    }
    unsafe { BUSY = true };
    set_status("Desinstalando ATOM...", 0);
    invalidate(hwnd);
    unsafe { UpdateWindow(hwnd) };

    match do_uninstall(&install_dir_path()) {
        Ok(()) => set_status("ATOM desinstalado do sistema.", 1),
        Err(err) => set_status(&format!("Erro na desinstala\u{e7}\u{e3}o: {err}"), 2),
    }
    unsafe {
        BUSY = false;
        HOVER = 0;
        PRESSED = 0;
    }
    invalidate(hwnd);
}

fn cursor_pos_in(hwnd: *mut c_void) -> (i32, i32) {
    let mut pt = Point { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
        ScreenToClient(hwnd, &mut pt);
    }
    (pt.x, pt.y)
}

unsafe extern "system" fn wnd_proc(
    hwnd: *mut c_void,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    match msg {
        WM_CREATE => {
            let hinst = unsafe { GetModuleHandleW(null()) };
            let face = wide("Segoe UI");
            let mk_font = |height: i32, weight: i32| unsafe {
                CreateFontW(
                    -height,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    0,
                    face.as_ptr(),
                )
            };
            unsafe {
                F_TITLE = mk_font(34, FW_BOLD);
                F_SUB = mk_font(15, FW_NORMAL);
                F_SMALL = mk_font(12, FW_NORMAL);
                F_SMALL_BOLD = mk_font(12, FW_SEMIBOLD);
                F_BODY = mk_font(15, FW_NORMAL);
                F_BTN = mk_font(15, FW_BOLD);
                HLOGO = LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, 60, 60, 0);
            }
            set_status(
                "Pronto para instalar. Escolha a pasta e clique em Instalar ATOM. O PATH do usu\u{e1}rio ser\u{e1} atualizado.",
                0,
            );
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PaintStruct {
                hdc: null_mut(),
                f_erase: 0,
                rc_paint: Rect::default(),
                f_restore: 0,
                f_inc_update: 0,
                rgb_reserved: [0; 32],
            };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            unsafe { paint(hwnd, hdc) };
            unsafe { EndPaint(hwnd, &ps) };
            0
        }
        WM_MOUSEMOVE => {
            let x = (l_param as u32 & 0xFFFF) as i16 as i32;
            let y = ((l_param as u32 >> 16) & 0xFFFF) as i16 as i32;
            let lay = get_layout(hwnd);
            let hit = hit_test(&lay, x, y);
            unsafe {
                if HOVER != hit {
                    HOVER = hit;
                    invalidate(hwnd);
                }
                if !TRACKING {
                    let mut tme = TrackMouseEvent {
                        cb_size: std::mem::size_of::<TrackMouseEvent>() as u32,
                        dw_flags: TME_LEAVE,
                        hwnd_track: hwnd,
                        dw_hover_time: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    TRACKING = true;
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            unsafe {
                TRACKING = false;
                if HOVER != 0 {
                    HOVER = 0;
                    invalidate(hwnd);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (l_param as u32 & 0xFFFF) as i16 as i32;
            let y = ((l_param as u32 >> 16) & 0xFFFF) as i16 as i32;
            let lay = get_layout(hwnd);
            let hit = hit_test(&lay, x, y);
            if hit == 4 {
                unsafe {
                    CHECKED = !CHECKED;
                    invalidate(hwnd);
                }
            } else if hit != 0 {
                unsafe {
                    PRESSED = hit;
                    HOVER = hit;
                    SetCapture(hwnd);
                    invalidate(hwnd);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let pressed = unsafe {
                let p = PRESSED;
                PRESSED = 0;
                p
            };
            if pressed != 0 {
                let (x, y) = cursor_pos_in(hwnd);
                let lay = get_layout(hwnd);
                let hit = hit_test(&lay, x, y);
                unsafe { ReleaseCapture() };
                if hit == pressed {
                    match pressed {
                        1 => run_install(hwnd),
                        2 => run_uninstall(hwnd),
                        3 => unsafe { PostQuitMessage(0) },
                        5 => {
                            pick_folder(hwnd);
                            invalidate(hwnd);
                        }
                        _ => {}
                    }
                }
                invalidate(hwnd);
            }
            0
        }
        WM_CAPTURECHANGED => {
            unsafe { PRESSED = 0 };
            invalidate(hwnd);
            0
        }
        WM_SETCURSOR => {
            let hit_area = (l_param as u32 & 0xFFFF) as u32;
            if hit_area == 1 {
                let (x, y) = cursor_pos_in(hwnd);
                let lay = get_layout(hwnd);
                let hit = hit_test(&lay, x, y);
                unsafe {
                    let cur = LoadCursorW(null_mut(), if hit != 0 { IDC_HAND } else { IDC_ARROW });
                    SetCursor(cur);
                }
                1
            } else {
                unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
            }
        }
        WM_DESTROY => {
            unsafe {
                for f in [F_TITLE, F_SUB, F_SMALL, F_SMALL_BOLD, F_BODY, F_BTN] {
                    if !f.is_null() {
                        DeleteObject(f);
                    }
                }
                if !HLOGO.is_null() {
                    DestroyIcon(HLOGO);
                }
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("/S") || a == "--silent") {
        let _ = do_install(true, &default_install_dir());
        return;
    }
    if args.iter().any(|a| a.eq_ignore_ascii_case("/uninstall")) {
        let _ = do_uninstall(&default_install_dir());
        return;
    }
    set_install_dir(&default_install_dir().to_string_lossy());

    let hinst = unsafe { GetModuleHandleW(null()) };
    let cls_name = wide("AtomSetupWnd");
    let wnd_title = wide(&format!("ATOM v{VERSION} - Instalador"));
    let h_icon = unsafe { LoadIconW(hinst, 1 as *const u16) };
    let bg_brush = unsafe { CreateSolidBrush(C_BG) };
    let wc = WndClassExW {
        cb_size: std::mem::size_of::<WndClassExW>() as u32,
        style: 0,
        lpfn_wnd_proc: Some(wnd_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: hinst,
        h_icon,
        h_cursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbr_background: bg_brush,
        lpsz_menu_name: null(),
        lpsz_class_name: cls_name.as_ptr(),
        h_icon_sm: h_icon,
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
            600,
            460,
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
        // Barra de titulo escura (Windows 10 20H1+ / Windows 11)
        let on: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, 20, &on as *const i32 as *const c_void, 4);
        let _ = DwmSetWindowAttribute(hwnd, 19, &on as *const i32 as *const c_void, 4);
        let caption = C_BG;
        let _ = DwmSetWindowAttribute(hwnd, 35, &caption as *const u32 as *const c_void, 4);
        let caption_text = C_TEXT;
        let _ = DwmSetWindowAttribute(hwnd, 36, &caption_text as *const u32 as *const c_void, 4);

        SendMessageW(hwnd, WM_SETICON, ICON_BIG, h_icon as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL, h_icon as isize);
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
