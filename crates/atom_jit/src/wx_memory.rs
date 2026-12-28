use std::ffi::c_void;

#[cfg(target_os = "windows")]
const MEM_COMMIT: u32 = 0x1000;
#[cfg(target_os = "windows")]
const MEM_RESERVE: u32 = 0x2000;
#[cfg(target_os = "windows")]
const MEM_RELEASE: u32 = 0x8000;
#[cfg(target_os = "windows")]
const PAGE_READWRITE: u32 = 0x04;
#[cfg(target_os = "windows")]
const PAGE_EXECUTE_READ: u32 = 0x20;

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(
        lpAddress: *mut c_void,
        dwSize: usize,
        flAllocationType: u32,
        flProtect: u32,
    ) -> *mut c_void;
    fn VirtualProtect(
        lpAddress: *mut c_void,
        dwSize: usize,
        flNewProtect: u32,
        lpflOldProtect: *mut u32,
    ) -> i32;
    fn VirtualFree(lpAddress: *mut c_void, dwSize: usize, dwFreeType: u32) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn FlushInstructionCache(
        hProcess: *mut c_void,
        lpBaseAddress: *const c_void,
        dwSize: usize,
    ) -> i32;
}

/// Página de código nativo W^X: nasce RW, copia o código e alterna para RX (OPT-05).
pub struct ExecutableCode {
    ptr: *mut u8,
    len: usize,
}

impl ExecutableCode {
    /// Aloca página RW, grava `machine_code` e alterna proteção para RX (nunca RWX).
    pub fn from_bytes(machine_code: &[u8]) -> Result<Self, String> {
        if machine_code.is_empty() {
            return Err("Código de máquina vazio".to_string());
        }
        let size = machine_code.len().max(4096);
        #[cfg(target_os = "windows")]
        {
            // SAFETY: `VirtualAlloc` retorna página alinhada e gravável (`PAGE_READWRITE`).
            let raw = unsafe {
                VirtualAlloc(
                    std::ptr::null_mut(),
                    size,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if raw.is_null() {
                return Err("Falha em VirtualAlloc".to_string());
            }
            let ptr = raw as *mut u8;
            // SAFETY: `ptr` tem `size >= machine_code.len()` bytes graváveis.
            unsafe {
                std::ptr::copy_nonoverlapping(machine_code.as_ptr(), ptr, machine_code.len());
            }
            let mut old_prot = 0u32;
            // SAFETY: alterna a página para `PAGE_EXECUTE_READ` (W^X: remove escrita).
            let ok = unsafe { VirtualProtect(raw, size, PAGE_EXECUTE_READ, &mut old_prot) };
            if ok == 0 {
                // SAFETY: libera a página alocada em caso de falha de proteção.
                unsafe { VirtualFree(raw, 0, MEM_RELEASE) };
                return Err("Falha em VirtualProtect para PAGE_EXECUTE_READ".to_string());
            }
            // SAFETY: sincroniza cache de instruções após alternar para RX.
            unsafe {
                FlushInstructionCache(GetCurrentProcess(), raw, machine_code.len());
            }
            Ok(Self { ptr, len: size })
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = size;
            Err("W^X implementado para Windows x64".to_string())
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Executa a função nativa seguindo a convenção Win64
    /// `extern "C" fn(*mut i64, *const JitRuntime, *mut i64, u64) -> i64`.
    ///
    /// # Safety
    ///
    /// `runtime` e `data` devem apontar para estruturas válidas durante a
    /// chamada, e `regs` deve ter espaço para todos os registradores que o
    /// código compilado acessa.
    pub unsafe fn call_win64_regs(
        &self,
        regs: &mut [i64],
        runtime: *const crate::JitRuntime,
        data: *mut i64,
        fn_ctx: u64,
    ) -> i64 {
        type JitFn = unsafe extern "C" fn(*mut i64, *const crate::JitRuntime, *mut i64, u64) -> i64;
        // SAFETY: `self.ptr` aponta para código x64 válido em página `PAGE_EXECUTE_READ`.
        let func: JitFn = unsafe { std::mem::transmute(self.ptr) };
        // SAFETY: o chamador garante `runtime`, `data` e `regs.as_mut_ptr()` válidos durante a chamada.
        unsafe { func(regs.as_mut_ptr(), runtime, data, fn_ctx) }
    }

    /// Endereço de entrada do código nativo.
    pub fn entry_ptr(&self) -> u64 {
        self.ptr as u64
    }
}

impl Drop for ExecutableCode {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if !self.ptr.is_null() {
            // SAFETY: `self.ptr` foi alocado por `VirtualAlloc` com `MEM_RESERVE`.
            unsafe {
                VirtualFree(self.ptr as *mut c_void, 0, MEM_RELEASE);
            }
        }
    }
}
