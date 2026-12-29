//! Codificação x64 Win64 mínima usada pelo JIT baseline e pelo OSR.
//!
//! Convenção: `rcx` aponta para o buffer `regs: *mut i64`; `rax` é o
//! acumulador em máquina; `rdx`, `r8` e `r9` são temporários voláteis.
//! Nenhuma instrução toca registradores callee-saved.

/// Emissor de bytes de máquina com fixups relativos de 32 bits.
#[derive(Debug, Default)]
pub(crate) struct Emitter {
    pub(crate) bytes: Vec<u8>,
}

impl Emitter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn pos(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    pub(crate) fn i32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// `mov rax, sign-extended imm32`.
    pub(crate) fn mov_rax_imm32(&mut self, imm: i32) {
        self.raw(&[0x48, 0xC7, 0xC0]);
        self.i32(imm);
    }

    /// `mov rax, imm64`.
    pub(crate) fn mov_rax_imm64(&mut self, imm: i64) {
        self.raw(&[0x48, 0xB8]);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// `mov edx, imm32` (zera a parte alta de `rdx`).
    #[allow(dead_code)]
    pub(crate) fn mov_edx_imm32(&mut self, imm: u32) {
        self.raw(&[0xBA]);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// `mov rdx, imm64`.
    pub(crate) fn mov_rdx_imm64(&mut self, imm: i64) {
        self.raw(&[0x48, 0xBA]);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// `mov qword ptr [rcx + disp32], r8` / `r9`.
    pub(crate) fn mov_mem_rcx_r8(&mut self, disp: i32) {
        self.raw(&[0x4C, 0x89, 0x81]);
        self.i32(disp);
    }

    pub(crate) fn mov_mem_rcx_r9(&mut self, disp: i32) {
        self.raw(&[0x4C, 0x89, 0x89]);
        self.i32(disp);
    }

    /// `mov r8, [rcx + disp32]`.
    pub(crate) fn mov_r8_mem_rcx(&mut self, disp: i32) {
        self.raw(&[0x4C, 0x8B, 0x81]);
        self.i32(disp);
    }

    /// `mov r9, [rcx + disp32]`.
    pub(crate) fn mov_r9_mem_rcx(&mut self, disp: i32) {
        self.raw(&[0x4C, 0x8B, 0x89]);
        self.i32(disp);
    }

    /// `mov rdx, r8`.
    pub(crate) fn mov_rdx_r8(&mut self) {
        self.raw(&[0x4C, 0x89, 0xC2]);
    }

    /// `mov r8d, imm32`.
    pub(crate) fn mov_r8d_imm32(&mut self, imm: u32) {
        self.raw(&[0x41, 0xB8]);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// `mov qword ptr [rcx + disp32], rdx`.
    pub(crate) fn mov_mem_rdx(&mut self, disp: i32) {
        self.raw(&[0x48, 0x89, 0x91]);
        self.i32(disp);
    }

    /// `cmp rax, rdx`.
    pub(crate) fn cmp_rax_rdx(&mut self) {
        self.raw(&[0x48, 0x39, 0xD0]);
    }

    /// `mov eax, imm32` (zera a parte alta de `rax`).
    pub(crate) fn mov_eax_imm32(&mut self, imm: u32) {
        self.raw(&[0xB8]);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// `mov rax, qword ptr [rcx + disp32]`.
    pub(crate) fn mov_rax_mem(&mut self, disp: i32) {
        self.raw(&[0x48, 0x8B, 0x81]);
        self.i32(disp);
    }

    /// `mov qword ptr [rcx + disp32], rax`.
    pub(crate) fn mov_mem_rax(&mut self, disp: i32) {
        self.raw(&[0x48, 0x89, 0x81]);
        self.i32(disp);
    }

    /// `mov rdx, qword ptr [rcx + disp32]`.
    pub(crate) fn mov_rdx_mem(&mut self, disp: i32) {
        self.raw(&[0x48, 0x8B, 0x91]);
        self.i32(disp);
    }

    /// `mov rdx, rax`.
    pub(crate) fn mov_rdx_rax(&mut self) {
        self.raw(&[0x48, 0x89, 0xC2]);
    }

    /// `mov rax, rdx`.
    pub(crate) fn mov_rax_rdx(&mut self) {
        self.raw(&[0x48, 0x89, 0xD0]);
    }

    /// `mov r8, rax`.
    pub(crate) fn mov_r8_rax(&mut self) {
        self.raw(&[0x49, 0x89, 0xC0]);
    }
    pub(crate) fn mov_r11_rax(&mut self) {
        self.raw(&[0x49, 0x89, 0xC3]);
    }

    /// `mov rax, r8`.
    pub(crate) fn mov_rax_r8(&mut self) {
        self.raw(&[0x4C, 0x89, 0xC0]);
    }

    /// `mov rax, r9`.
    pub(crate) fn mov_rax_r9(&mut self) {
        self.raw(&[0x4C, 0x89, 0xC8]);
    }

    /// `mov r9, rax`.
    pub(crate) fn mov_r9_rax(&mut self) {
        self.raw(&[0x49, 0x89, 0xC1]);
    }

    /// `mov r8, rcx`.
    pub(crate) fn mov_r8_rcx(&mut self) {
        self.raw(&[0x49, 0x89, 0xC8]);
    }

    /// `mov rcx, r8`.
    pub(crate) fn mov_rcx_r8(&mut self) {
        self.raw(&[0x4C, 0x89, 0xC1]);
    }

    /// `mov ecx, r9d`.
    pub(crate) fn mov_ecx_r9d(&mut self) {
        self.raw(&[0x44, 0x89, 0xC9]);
    }

    /// `xor eax, eax`.
    pub(crate) fn xor_eax_eax(&mut self) {
        self.raw(&[0x31, 0xC0]);
    }

    /// `add rdx, rax`.
    pub(crate) fn add_rdx_rax(&mut self) {
        self.raw(&[0x48, 0x01, 0xC2]);
    }

    /// `sub rdx, rax`.
    pub(crate) fn sub_rdx_rax(&mut self) {
        self.raw(&[0x48, 0x29, 0xC2]);
    }

    /// `imul rdx, rax`.
    pub(crate) fn imul_rdx_rax(&mut self) {
        self.raw(&[0x48, 0x0F, 0xAF, 0xD0]);
    }

    /// `add rdx, imm8`.
    pub(crate) fn add_rdx_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xC2, imm as u8]);
    }

    /// `sub rdx, imm8`.
    pub(crate) fn sub_rdx_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xEA, imm as u8]);
    }

    /// `neg rdx`.
    pub(crate) fn neg_rdx(&mut self) {
        self.raw(&[0x48, 0xF7, 0xDA]);
    }

    /// `not rax`.
    pub(crate) fn not_rax(&mut self) {
        self.raw(&[0x48, 0xF7, 0xD0]);
    }

    /// `or rax, rdx`.
    pub(crate) fn or_rax_rdx(&mut self) {
        self.raw(&[0x48, 0x09, 0xD0]);
    }

    /// `xor rax, rdx`.
    pub(crate) fn xor_rax_rdx(&mut self) {
        self.raw(&[0x48, 0x31, 0xD0]);
    }

    /// `and rax, rdx`.
    pub(crate) fn and_rax_rdx(&mut self) {
        self.raw(&[0x48, 0x21, 0xD0]);
    }

    /// `cmp rdx, rax`.
    pub(crate) fn cmp_rdx_rax(&mut self) {
        self.raw(&[0x48, 0x39, 0xC2]);
    }

    /// `cmp rdx, sign-extended imm32`.
    pub(crate) fn cmp_rdx_imm32(&mut self, imm: i32) {
        self.raw(&[0x48, 0x81, 0xFA]);
        self.i32(imm);
    }

    /// `cmp r8, sign-extended imm8`.
    pub(crate) fn cmp_r8_imm8(&mut self, imm: i8) {
        self.raw(&[0x49, 0x83, 0xF8, imm as u8]);
    }

    /// `test rax, rax`.
    pub(crate) fn test_rax_rax(&mut self) {
        self.raw(&[0x48, 0x85, 0xC0]);
    }

    /// `test rdx, rdx`.
    pub(crate) fn test_rdx_rdx(&mut self) {
        self.raw(&[0x48, 0x85, 0xD2]);
    }

    /// `test r8, r8`.
    pub(crate) fn test_r8_r8(&mut self) {
        self.raw(&[0x4D, 0x85, 0xC0]);
    }

    /// `setcc al; movzx eax, al`.
    pub(crate) fn setcc_al(&mut self, second_opcode: u8) {
        self.raw(&[0x0F, second_opcode, 0xC0]);
        self.raw(&[0x0F, 0xB6, 0xC0]);
    }

    /// `cqo`.
    pub(crate) fn cqo(&mut self) {
        self.raw(&[0x48, 0x99]);
    }

    /// `idiv r8`.
    pub(crate) fn idiv_r8(&mut self) {
        self.raw(&[0x49, 0xF7, 0xF8]);
    }

    /// `ret`.
    pub(crate) fn ret(&mut self) {
        self.bytes.push(0xC3);
    }

    /// `jmp rel32`; retorna a posição dos 4 bytes de deslocamento.
    pub(crate) fn jmp_rel32(&mut self) -> usize {
        self.bytes.push(0xE9);
        let patch = self.bytes.len();
        self.bytes.extend_from_slice(&[0, 0, 0, 0]);
        patch
    }

    /// `jcc rel32`; retorna a posição dos 4 bytes de deslocamento.
    pub(crate) fn jcc_rel32(&mut self, opcode: u8) -> usize {
        self.bytes.extend_from_slice(&[0x0F, opcode, 0, 0, 0, 0]);
        self.bytes.len() - 4
    }

    /// `mov qword ptr [rcx], imm32`.
    pub(crate) fn mov_mem0_imm32(&mut self, imm: i32) {
        self.raw(&[0x48, 0xC7, 0x01]);
        self.i32(imm);
    }

    /// `push rcx` / `push rdx` / `pop rcx` / `pop rdx`.
    pub(crate) fn push_rcx(&mut self) {
        self.bytes.push(0x51);
    }

    pub(crate) fn push_rdx(&mut self) {
        self.bytes.push(0x52);
    }

    pub(crate) fn pop_rcx(&mut self) {
        self.bytes.push(0x59);
    }

    pub(crate) fn pop_rdx(&mut self) {
        self.bytes.push(0x5A);
    }

    /// `sub rsp, imm8` / `add rsp, imm8`.
    pub(crate) fn sub_rsp_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xEC, imm as u8]);
    }

    pub(crate) fn add_rsp_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xC4, imm as u8]);
    }

    /// `mov qword ptr [rsp + disp8], rax/rcx/rdx/imm32`.
    pub(crate) fn mov_rsp_mem_rax(&mut self, disp: i8) {
        self.raw(&[0x48, 0x89, 0x44, 0x24, disp as u8]);
    }

    pub(crate) fn mov_rsp_mem_rcx(&mut self, disp: i8) {
        self.raw(&[0x48, 0x89, 0x4C, 0x24, disp as u8]);
    }

    pub(crate) fn mov_rsp_mem_imm32(&mut self, disp: i8, imm: i32) {
        self.raw(&[0x48, 0xC7, 0x44, 0x24, disp as u8]);
        self.i32(imm);
    }

    /// `mov dword ptr [rsp + disp8], imm32`.
    pub(crate) fn mov_rsp_mem_u32(&mut self, disp: i8, imm: u32) {
        self.raw(&[0xC7, 0x44, 0x24, disp as u8]);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// `mov rax, qword ptr [rsp + disp8]`.
    pub(crate) fn mov_rax_rsp_mem(&mut self, disp: i8) {
        self.raw(&[0x48, 0x8B, 0x44, 0x24, disp as u8]);
    }

    /// `lea rdx, [rsp + disp8]`.
    pub(crate) fn lea_rdx_rsp(&mut self, disp: i8) {
        self.raw(&[0x48, 0x8D, 0x54, 0x24, disp as u8]);
    }

    /// `mov rcx, qword ptr [rdx]`.
    pub(crate) fn mov_rcx_mem_rdx(&mut self) {
        self.raw(&[0x48, 0x8B, 0x0A]);
    }

    /// `mov rax, qword ptr [rdx + disp8]`.
    pub(crate) fn mov_rax_mem_rdx(&mut self, disp: i8) {
        self.raw(&[0x48, 0x8B, 0x42, disp as u8]);
    }

    /// `mov rax, qword ptr [r9 + disp32]`.
    pub(crate) fn mov_rax_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x49, 0x8B, 0x81]);
        self.i32(disp);
    }

    /// `mov qword ptr [r9 + disp32], rdx`.
    pub(crate) fn mov_mem_r9_rdx(&mut self, disp: i32) {
        self.raw(&[0x49, 0x89, 0x91]);
        self.i32(disp);
    }

    /// `add rax, imm8`.
    pub(crate) fn add_rax_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xC0, imm as u8]);
    }

    /// `call rax`.
    pub(crate) fn call_rax(&mut self) {
        self.raw(&[0xFF, 0xD0]);
    }

    /// `cmp qword ptr [r9 + disp32], rax`? Não: `cmp rax, [r9 + disp32]`.
    pub(crate) fn cmp_rax_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x49, 0x3B, 0x81]);
        self.i32(disp);
    }

    /// `cmp rdx, qword ptr [r9 + disp32]`.
    pub(crate) fn cmp_rdx_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x49, 0x3B, 0x91]);
        self.i32(disp);
    }

    /// `mov r11, [r9 + disp32]`.
    pub(crate) fn mov_r11_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x4D, 0x8B, 0x99]);
        self.i32(disp);
    }

    /// `mov r8, [r9 + disp32]`.
    pub(crate) fn mov_r8_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x4D, 0x8B, 0x81]);
        self.i32(disp);
    }

    /// `mov r10, [r9 + disp32]`.
    pub(crate) fn mov_r10_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x4D, 0x8B, 0x91]);
        self.i32(disp);
    }

    /// `mov r9, [r9 + disp32]`.
    pub(crate) fn mov_r9_mem_r9(&mut self, disp: i32) {
        self.raw(&[0x4D, 0x8B, 0x89]);
        self.i32(disp);
    }

    /// `mov eax, r10d`.
    pub(crate) fn mov_eax_r10d(&mut self) {
        self.raw(&[0x44, 0x89, 0xD0]);
    }

    /// `sub rsp, rax`.
    pub(crate) fn sub_rsp_rax(&mut self) {
        self.raw(&[0x48, 0x29, 0xC4]);
    }

    /// `shr r10, imm8`.
    pub(crate) fn shr_r10_imm8(&mut self, imm: u8) {
        self.raw(&[0x49, 0xC1, 0xEA, imm]);
    }

    /// `lea rcx, [rsp + 8]`.
    pub(crate) fn lea_rcx_rsp8(&mut self) {
        self.raw(&[0x48, 0x8D, 0x4C, 0x24, 0x08]);
    }

    /// `mov rax, [r12 + disp8]`.
    pub(crate) fn mov_rax_mem_r12(&mut self, disp: i8) {
        self.raw(&[0x49, 0x8B, 0x44, 0x24, disp as u8]);
    }

    /// `mov rax, [rax + disp32]`.
    pub(crate) fn mov_rax_mem_rax(&mut self, disp: i32) {
        self.raw(&[0x48, 0x8B, 0x80]);
        self.i32(disp);
    }

    /// `mov [rcx + r10 + disp32], rax`.
    pub(crate) fn mov_mem_rcx_r10_rax(&mut self, disp: i32) {
        self.raw(&[0x4A, 0x89, 0x84, 0x11]);
        self.i32(disp);
    }

    /// `call r11`.
    pub(crate) fn call_r11(&mut self) {
        self.raw(&[0x41, 0xFF, 0xD3]);
    }

    /// `push r12` / `pop r12` / `mov r12, rsp` / `mov rsp, r12`.
    pub(crate) fn push_r12(&mut self) {
        self.raw(&[0x41, 0x54]);
    }

    pub(crate) fn pop_r12(&mut self) {
        self.raw(&[0x41, 0x5C]);
    }

    pub(crate) fn mov_r12_rsp(&mut self) {
        self.raw(&[0x49, 0x89, 0xE4]);
    }

    pub(crate) fn mov_rsp_r12(&mut self) {
        self.raw(&[0x4C, 0x89, 0xE4]);
    }

    /// `cmp rsp, [rdx + disp8]`.
    pub(crate) fn cmp_rsp_mem_rdx(&mut self, disp: i8) {
        self.raw(&[0x48, 0x3B, 0x62, disp as u8]);
    }

    /// `cmp rdx, imm8`.
    pub(crate) fn cmp_rdx_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xFA, imm as u8]);
    }

    /// `cmp rax, imm8`.
    pub(crate) fn cmp_rax_imm8(&mut self, imm: i8) {
        self.raw(&[0x48, 0x83, 0xF8, imm as u8]);
    }

    /// Corrige um salto relativo para `target`.
    pub(crate) fn patch_rel32(&mut self, patch: usize, target: usize) {
        let rel = target as isize - (patch as isize + 4);
        let rel = i32::try_from(rel).expect("salto x64 fora da faixa rel32");
        self.bytes[patch..patch + 4].copy_from_slice(&rel.to_le_bytes());
    }
}
