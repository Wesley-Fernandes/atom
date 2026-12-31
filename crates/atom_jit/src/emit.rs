//! Emissão de código x64 para o JIT baseline e para regiões OSR.

use std::collections::HashMap;

use atom_bytecode::Op;

use crate::baseline::{CompiledJitFunction, OptPassSummary, SpeculationPlan};
use crate::codegen::{
    AccKind, Codegen, CompileMode, DeoptKey, DeoptPatch, DeoptRestore, FixTarget, JumpFixup,
    acc_out_kind, const_i32, emit_exit_stub, exit_kind, static_supported,
};
use crate::liveness::Instruction;
use crate::stackmap::{DeoptMetadata, LiveSite, OsrMeta, SlotKind, StackMap};
use crate::wx_memory::ExecutableCode;
use crate::{JIT_EMPTY_SENTINEL, JIT_WHOLE_DEOPT_AFTER_CALL, JIT_WHOLE_DEOPT_AT_PC};

impl<'a> Codegen<'a> {
    fn reg_disp(&self, register: u32) -> Result<i32, String> {
        if register as usize >= self.reg_count {
            return Err("Registrador fora da faixa".to_string());
        }
        Ok(((1 + register as usize) * 8) as i32)
    }

    fn arg_disp(&self, index: u32) -> i32 {
        ((1 + self.reg_count + index as usize) * 8) as i32
    }

    fn acc_disp(&self) -> i32 {
        (self.acc_slot * 8) as i32
    }

    /// Slot extra (após o acumulador) onde o ponteiro `JitRuntime` é salvo no
    /// prólogo das funções que chamam helpers de runtime.
    fn runtime_disp(&self) -> i32 {
        ((self.acc_slot + 1) * 8) as i32
    }

    fn name_cache_offset(&self, cache_index: usize) -> i32 {
        ((self.call_slots.len() * 5 + cache_index * 2) * 8) as i32
    }

    fn clear_name_cache(&mut self) {
        if self.name_slots.is_empty() {
            return;
        }
        let Some(data_slot) = self.data_slot else {
            return;
        };
        self.em.mov_r9_mem_rcx((data_slot * 8) as i32);
        self.em.raw(&[0x31, 0xD2]); // xor edx, edx
        for cache_index in 0..self.name_slots.len() {
            self.em.mov_mem_r9_rdx(self.name_cache_offset(cache_index));
        }
    }

    fn push_deopt(
        &mut self,
        patch: usize,
        pc: usize,
        restore: DeoptRestore,
        acc_kind: AccKind,
    ) -> Result<(), String> {
        let (_, acc_live) = self
            .liveness
            .live_before(pc)
            .ok_or_else(|| "pc sem vivência".to_string())?;
        let kind = exit_kind(acc_kind, acc_live)?;
        let key = match self.mode {
            CompileMode::Whole => DeoptKey::Whole,
            CompileMode::Osr { .. } => DeoptKey::Osr {
                pc: pc as u32,
                restore,
                kind,
            },
        };
        self.deopt_patches.push(DeoptPatch { patch, key });
        self.deopt_points.push(DeoptMetadata {
            guard_id: self.deopt_points.len() as u32,
            resume_pc: pc as u32,
            stack_map: StackMap {
                bytecode_pc: pc as u32,
                live_slots: if acc_live {
                    vec![(u16::MAX, SlotKind::Value)]
                } else {
                    Vec::new()
                },
            },
        });
        Ok(())
    }

    fn push_deopt_at_pc(&mut self, patch: usize, pc: usize) -> Result<(), String> {
        if !matches!(self.mode, CompileMode::Whole) {
            return Err("deopt em PC só é suportado para funções inteiras".to_string());
        }
        let stack_map = self.stack_map_at_pc(pc)?;
        self.deopt_patches.push(DeoptPatch {
            patch,
            key: DeoptKey::WholeAt { pc: pc as u32 },
        });
        self.deopt_points.push(DeoptMetadata {
            guard_id: self.deopt_points.len() as u32,
            resume_pc: pc as u32,
            stack_map,
        });
        Ok(())
    }

    fn stack_map_at_pc(&self, pc: usize) -> Result<StackMap, String> {
        let (live_regs, acc_live) = self
            .liveness
            .live_before(pc)
            .ok_or_else(|| "pc sem vivência".to_string())?;
        let index = self
            .liveness
            .index_of(pc)
            .ok_or_else(|| "pc sem instrução".to_string())?;
        let mut live_slots = Vec::with_capacity(live_regs.len() + usize::from(acc_live));
        for &register in live_regs {
            let kind = self
                .reg_in
                .get(index)
                .and_then(|kinds| kinds.get(usize::from(register)))
                .copied()
                .unwrap_or(AccKind::Bottom);
            let slot_kind = match kind {
                AccKind::Int => SlotKind::Int32,
                AccKind::Bool => SlotKind::Bool,
                AccKind::Raw => SlotKind::Value,
                AccKind::Bottom | AccKind::Unknown => {
                    return Err("registrador vivo sem tipo restaurável no deopt".to_string());
                }
            };
            live_slots.push((register, slot_kind));
        }
        if acc_live {
            let kind = self.acc_in[index];
            let slot_kind = match kind {
                AccKind::Int => SlotKind::Int32,
                AccKind::Bool => SlotKind::Bool,
                AccKind::Raw => SlotKind::Value,
                AccKind::Bottom | AccKind::Unknown => {
                    return Err("acumulador vivo sem tipo restaurável no deopt".to_string());
                }
            };
            live_slots.push((u16::MAX, slot_kind));
        }
        Ok(StackMap {
            bytecode_pc: pc as u32,
            live_slots,
        })
    }

    fn guard_fit_rdx(
        &mut self,
        pc: usize,
        restore: DeoptRestore,
        acc_kind: AccKind,
    ) -> Result<(), String> {
        // movsxd r8, edx; cmp rdx, r8; jne deopt
        self.em.raw(&[0x4C, 0x63, 0xC2, 0x4C, 0x39, 0xC2]);
        let patch = self.em.jcc_rel32(0x85);
        self.push_deopt(patch, pc, restore, acc_kind)
    }

    fn guard_fit_rax(
        &mut self,
        pc: usize,
        restore: DeoptRestore,
        acc_kind: AccKind,
    ) -> Result<(), String> {
        // movsxd rdx, eax; cmp rax, rdx; jne deopt
        self.em.raw(&[0x48, 0x63, 0xD0, 0x48, 0x39, 0xD0]);
        let patch = self.em.jcc_rel32(0x85);
        self.push_deopt(patch, pc, restore, acc_kind)
    }

    fn exit_or_err(
        &mut self,
        pc: usize,
        acc_kind: AccKind,
        acc_live: bool,
    ) -> Result<bool, String> {
        if matches!(self.mode, CompileMode::Whole) {
            return Err(format!(
                "Instrução em pc {pc} exige fallback do interpretador"
            ));
        }
        let kind = exit_kind(acc_kind, acc_live)?;
        let acc_disp = self.acc_disp();
        emit_exit_stub(&mut self.em, pc as u32, kind, acc_disp, false);
        Ok(false)
    }

    fn make_fixup(&mut self, target_pc: usize, acc_out: AccKind) -> Result<FixTarget, String> {
        match self.mode {
            CompileMode::Osr { header_pc } if target_pc < header_pc => {
                let (_, acc_live) = self
                    .liveness
                    .live_before(target_pc)
                    .ok_or_else(|| format!("salto para pc inválido {target_pc}"))?;
                let kind = exit_kind(acc_out, acc_live)?;
                Ok(FixTarget::Exit {
                    pc: target_pc,
                    kind,
                })
            }
            _ => {
                if self.liveness.index_of(target_pc).is_none() {
                    return Err(format!("salto para pc inválido {target_pc}"));
                }
                Ok(FixTarget::Pc(target_pc))
            }
        }
    }

    fn load_rdx_reg(&mut self, instruction: &Instruction) -> Result<(), String> {
        let disp = self.reg_disp(instruction.args[0])?;
        self.em.mov_rdx_mem(disp);
        Ok(())
    }

    fn emit_instruction(&mut self, index: usize) -> Result<bool, String> {
        use Op::*;
        let instruction = self.liveness.instructions[index];
        let pc = instruction.pc;
        let acc_in = self.acc_in.get(index).copied().unwrap_or(AccKind::Bottom);
        let (_, acc_live) = self.liveness.live_before(pc).unwrap_or((&[], false));
        if !static_supported(self.func, &instruction, self.mode) {
            return self.exit_or_err(pc, acc_in, acc_live);
        }
        match instruction.op {
            LoadConst => {
                if let Some(value) = const_i32(self.func, &instruction) {
                    self.em.mov_rax_imm32(value);
                } else {
                    if !matches!(self.mode, CompileMode::Whole) {
                        return self.exit_or_err(pc, acc_in, acc_live);
                    }
                    let runtime_disp = self.runtime_disp();
                    let fn_ctx_disp = (self
                        .fn_ctx_slot
                        .ok_or_else(|| "LoadConst sem slot de contexto".to_string())?
                        * 8) as i32;
                    if acc_live {
                        self.em.mov_mem_rax(self.acc_disp());
                    }
                    self.em.push_rcx();
                    self.em.push_rdx();
                    self.em.sub_rsp_imm8(40);
                    self.em.mov_rdx_mem(runtime_disp);
                    self.em.mov_rax_mem_rdx(56); // runtime.load_const
                    self.em.mov_r8_mem_rcx(fn_ctx_disp); // handle da função atual
                    self.em.mov_rcx_mem_rdx(); // runtime.ctx
                    self.em.mov_rdx_r8();
                    self.em.mov_r8d_imm32(instruction.args[0]);
                    self.em.call_rax();
                    self.em.add_rsp_imm8(40);
                    self.em.pop_rdx();
                    self.em.pop_rcx();
                    self.em.test_rax_rax();
                    let abort = self.em.jcc_rel32(0x84);
                    self.abort_patches.push(abort);
                }
                Ok(true)
            }
            LoadArg => {
                let disp = self.arg_disp(instruction.args[0]);
                self.em.mov_rax_mem(disp);
                Ok(true)
            }
            LoadReg => {
                let disp = self.reg_disp(instruction.args[0])?;
                self.em.mov_rax_mem(disp);
                Ok(true)
            }
            LoadRegTdz => {
                let disp = self.reg_disp(instruction.args[0])?;
                self.em.mov_rax_mem(disp);
                self.em.mov_rdx_imm64(JIT_EMPTY_SENTINEL);
                self.em.cmp_rax_rdx();
                let tdz = self.em.jcc_rel32(0x84); // je deopt
                self.push_deopt(tdz, pc, DeoptRestore::None, acc_in)?;
                Ok(true)
            }
            LoadTdz => {
                let register = instruction.args[0];
                let disp = self.reg_disp(register)?;
                self.em.mov_rdx_imm64(JIT_EMPTY_SENTINEL);
                self.em.mov_mem_rdx(disp);
                self.written_regs.insert(register as u16);
                self.stack_maps.push(StackMap {
                    bytecode_pc: pc as u32,
                    live_slots: vec![(register as u16, SlotKind::Int32)],
                });
                Ok(true)
            }
            LoadUndefined => {
                self.em
                    .mov_rax_imm64(atom_value::Value::UNDEFINED.to_bits() as i64);
                Ok(true)
            }
            LoadName => {
                if !matches!(self.mode, CompileMode::Whole) {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let name_index = instruction.args[0];
                let cache_index = *self
                    .name_slots
                    .get(&index)
                    .ok_or_else(|| "LoadName sem índice de cache".to_string())?;
                let data_slot = self
                    .data_slot
                    .ok_or_else(|| "LoadName sem slot de cache".to_string())?;
                let ctx_slot = self
                    .fn_ctx_slot
                    .ok_or_else(|| "LoadName sem slot de contexto".to_string())?;
                let cache_off = self.name_cache_offset(cache_index);
                let ctx_disp = (ctx_slot * 8) as i32;
                let data_disp = (data_slot * 8) as i32;
                self.em.mov_rax_mem(ctx_disp);
                self.em.add_rax_imm8(1); // cache key 0 remains the empty sentinel
                self.em.mov_r9_mem_rcx(data_disp);
                self.em.cmp_rax_mem_r9(cache_off);
                let miss = self.em.jcc_rel32(0x85); // jne slow
                self.em.mov_rax_mem_r9(cache_off + 8);
                let hit_done = self.em.jmp_rel32();
                let slow = self.em.pos();
                self.em.patch_rel32(miss, slow);
                let rt = self.runtime_disp();
                self.em.push_rcx();
                self.em.push_rdx();
                self.em.sub_rsp_imm8(40);
                self.em.mov_r8_mem_rcx(ctx_disp); // r8 = handle de contexto
                self.em.mov_r9_mem_rcx(data_disp);
                self.em.raw(&[0x31, 0xD2]); // xor edx, edx
                self.em.mov_mem_r9_rdx(cache_off);
                self.em.mov_rdx_mem(rt); // rdx = JitRuntime*
                self.em.mov_rax_mem_rdx(8); // runtime.resolve_name
                self.em.mov_r9_mem_rcx(data_disp);
                self.em.raw(&[0x49, 0x81, 0xC1]); // add r9, imm32
                self.em.i32(cache_off);
                self.em.mov_rcx_mem_rdx(); // rcx = runtime.ctx
                self.em.mov_rdx_r8(); // rdx = handle
                self.em.mov_r8d_imm32(name_index); // r8d = índice do nome
                self.em.call_rax();
                self.em.add_rsp_imm8(40);
                self.em.pop_rdx();
                self.em.pop_rcx();
                self.em.test_rax_rax();
                let abort = self.em.jcc_rel32(0x84); // je abort (bits == 0)
                self.abort_patches.push(abort);
                self.em.mov_r9_mem_rcx(data_disp);
                self.em.mov_rdx_mem(ctx_disp);
                self.em.add_rdx_imm8(1);
                self.em.cmp_rdx_mem_r9(cache_off);
                let cached = self.em.jcc_rel32(0x84); // je cacheable binding
                self.clear_name_cache();
                let loaded = self.em.pos();
                self.em.patch_rel32(cached, loaded);
                self.em.patch_rel32(hit_done, loaded);
                Ok(true)
            }
            GetProp => {
                if !matches!(self.mode, CompileMode::Whole) {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let object_reg = instruction.args[0];
                let object_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(object_reg as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if object_kind != AccKind::Raw {
                    return Err("GetProp no JIT exige objeto em registrador Raw".to_string());
                }
                let object_disp = self.reg_disp(object_reg)?;
                let runtime_disp = self.runtime_disp();

                if acc_live {
                    self.em.mov_mem_rax(self.acc_disp());
                }
                self.em.mov_rax_mem(object_disp);
                self.em.push_rcx();
                self.em.push_rdx();
                self.em.sub_rsp_imm8(88);
                self.em.mov_rsp_mem_rax(32); // object bits
                self.em.mov_rsp_mem_u32(40, instruction.args[1]); // constant index
                self.em.mov_rsp_mem_u32(44, instruction.args[2]); // feedback slot
                self.em.raw(&[0x31, 0xC0]); // xor eax, eax
                self.em.mov_rsp_mem_rax(48); // output
                self.em.mov_rdx_mem(runtime_disp);
                self.em.mov_rax_mem_rdx(32); // runtime.get_prop
                self.em.mov_rcx_mem_rdx(); // runtime.ctx
                self.em.lea_rdx_rsp(32); // request
                self.em.call_rax();
                self.em.test_rax_rax();
                let failed = self.em.jcc_rel32(0x85);
                self.em.mov_rax_rsp_mem(48);
                self.em.add_rsp_imm8(88);
                self.em.pop_rdx();
                self.em.pop_rcx();
                let done = self.em.jmp_rel32();

                let failed_pos = self.em.pos();
                self.em.patch_rel32(failed, failed_pos);
                self.em.add_rsp_imm8(88);
                self.em.pop_rdx();
                self.em.pop_rcx();
                self.em.cmp_rax_imm8(1);
                let fallback = self.em.jcc_rel32(0x84);
                let abort = self.em.jmp_rel32();
                self.push_deopt_at_pc(fallback, pc)?;
                self.abort_patches.push(abort);
                let after = self.em.pos();
                self.em.patch_rel32(done, after);
                Ok(true)
            }
            SetProp => {
                if !matches!(self.mode, CompileMode::Whole) {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let object_reg = instruction.args[0];
                let object_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(object_reg as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if object_kind != AccKind::Raw {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let value_kind = match acc_in {
                    AccKind::Int => SlotKind::Int32,
                    AccKind::Bool => SlotKind::Bool,
                    AccKind::Raw => SlotKind::Value,
                    AccKind::Bottom | AccKind::Unknown => {
                        return self.exit_or_err(pc, acc_in, acc_live);
                    }
                };
                if acc_live {
                    self.em.mov_mem_rax(self.acc_disp());
                }
                let object_disp = self.reg_disp(object_reg)?;
                let runtime_disp = self.runtime_disp();
                self.em.push_rcx();
                self.em.push_rdx();
                self.em.sub_rsp_imm8(88);
                self.em.mov_rax_mem(object_disp);
                self.em.mov_rsp_mem_rax(32); // object bits
                self.em.mov_rax_mem(self.acc_disp());
                self.em.mov_rsp_mem_rax(40); // value bits
                self.em.mov_rsp_mem_u32(48, instruction.args[1]); // constant index
                self.em.mov_rsp_mem_u32(52, instruction.args[2]); // feedback slot
                self.em.mov_rsp_mem_u32(56, value_kind as u32);
                self.em.mov_rdx_mem(runtime_disp);
                self.em.mov_rax_mem_rdx(48); // runtime.set_prop
                self.em.mov_rcx_mem_rdx(); // runtime.ctx
                self.em.lea_rdx_rsp(32); // request
                self.em.call_rax();
                self.em.test_rax_rax();
                let failed = self.em.jcc_rel32(0x85);
                self.em.add_rsp_imm8(88);
                self.em.pop_rdx();
                self.em.pop_rcx();
                if acc_live {
                    self.em.mov_rax_mem(self.acc_disp());
                }
                let done = self.em.jmp_rel32();

                let failed_pos = self.em.pos();
                self.em.patch_rel32(failed, failed_pos);
                self.em.add_rsp_imm8(88);
                self.em.pop_rdx();
                self.em.pop_rcx();
                self.em.cmp_rax_imm8(1);
                let fallback = self.em.jcc_rel32(0x84);
                let abort = self.em.jmp_rel32();
                self.push_deopt_at_pc(fallback, pc)?;
                self.abort_patches.push(abort);
                let after = self.em.pos();
                self.em.patch_rel32(done, after);
                Ok(true)
            }
            Call => {
                if !matches!(self.mode, CompileMode::Whole) {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let func_reg = instruction.args[0];
                let this_reg = instruction.args[1];
                let first_arg = instruction.args[2];
                let argc = instruction.args[3];
                let kinds = self.reg_in.get(index).cloned().unwrap_or_default();
                let kind_of =
                    |reg: u32| kinds.get(reg as usize).copied().unwrap_or(AccKind::Bottom);
                if kind_of(func_reg) != AccKind::Raw || kind_of(this_reg) != AccKind::Raw {
                    return Err("Call no JIT exige callee e this crus em registradores".to_string());
                }
                let mut raw_mask = 0u64;
                let mut bool_mask = 0u64;
                let mut generic_call = argc == 0;
                for offset in 0..argc {
                    let bit = 1u64.checked_shl(offset).unwrap_or(0);
                    match kind_of(first_arg + offset) {
                        AccKind::Int => {}
                        AccKind::Bool => {
                            generic_call = true;
                            bool_mask |= bit;
                        }
                        AccKind::Raw => {
                            generic_call = true;
                            raw_mask |= bit;
                        }
                        AccKind::Bottom | AccKind::Unknown => {
                            return self.exit_or_err(pc, acc_in, acc_live);
                        }
                    }
                }
                if generic_call && argc > u64::BITS {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let func_disp = self.reg_disp(func_reg)?;
                let this_disp = self.reg_disp(this_reg)?;
                let first_disp = self.reg_disp(first_arg)?;
                let data_slot = self
                    .data_slot
                    .ok_or_else(|| "Call sem slot de cache".to_string())?;
                let call_idx = *self
                    .call_slots
                    .get(&index)
                    .ok_or_else(|| "Call sem índice de cache".to_string())?;
                let data_disp = (data_slot * 8) as i32;
                let cache_off = (call_idx as i32) * 40;
                let generic_skip = generic_call.then(|| self.em.jmp_rel32());
                // Caminho rápido: cache persistente + chamada nativa direta.
                self.em.mov_rax_mem(func_disp);
                self.em.mov_r9_mem_rcx(data_disp);
                self.em.cmp_rax_mem_r9(cache_off);
                let miss = self.em.jcc_rel32(0x85); // jne slow
                self.em.mov_rdx_mem(self.runtime_disp());
                self.em.cmp_rsp_mem_rdx(24);
                let too_deep = self.em.jcc_rel32(0x82); // jb slow
                self.em.mov_r11_mem_r9(cache_off + 8); // entry
                self.em.mov_r8_mem_r9(cache_off + 16); // data do filho
                self.em.mov_r10_mem_r9(cache_off + 24); // frame|arg_disp
                self.em.mov_r9_mem_r9(cache_off + 32); // fn_ctx do filho
                self.em.push_rcx();
                self.em.push_r12();
                self.em.mov_r12_rsp();
                self.em.mov_eax_r10d();
                self.em.sub_rsp_rax();
                self.em.sub_rsp_imm8(8);
                self.em.lea_rcx_rsp8();
                self.em.mov_mem0_imm32(0); // regs[0] = 0
                self.em.shr_r10_imm8(32); // r10 = arg_disp
                for offset in 0..argc {
                    let src_disp = self.reg_disp(first_arg + offset)?;
                    self.em.mov_rax_mem_r12(8);
                    self.em.mov_rax_mem_rax(src_disp);
                    self.em.mov_mem_rcx_r10_rax((offset as i32) * 8);
                }
                self.em.call_r11();
                self.em.mov_rsp_r12();
                self.em.pop_r12();
                self.em.pop_rcx();
                self.em.test_rdx_rdx();
                let fast_failed = self.em.jcc_rel32(0x85); // jnz .fast_failed
                let fast_done_jmp = self.em.jmp_rel32();
                let fast_failed_pos = self.em.pos();
                self.em.patch_rel32(fast_failed, fast_failed_pos);
                self.em.cmp_rdx_imm8(1);
                let fast_deopt = self.em.jcc_rel32(0x84); // je deopt
                let fast_abort = self.em.jmp_rel32();
                self.push_deopt_at_pc(fast_deopt, pc)?;
                self.abort_patches.push(fast_abort);
                // Caminho lento: helper de runtime (também preenche o cache).
                let slow_pos = self.em.pos();
                if let Some(patch) = generic_skip {
                    self.em.patch_rel32(patch, slow_pos);
                }
                self.em.patch_rel32(miss, slow_pos);
                self.em.patch_rel32(too_deep, slow_pos);
                self.em.push_rcx();
                self.em.push_rdx();
                self.em.sub_rsp_imm8(104);
                // JitCallRequest em [rsp+32]: shadow space em [rsp..32).
                self.em.mov_rsp_mem_rcx(32); // regs
                self.em.mov_rsp_mem_u32(40, first_disp as u32); // first_arg_disp
                self.em.mov_rsp_mem_u32(44, argc); // argc
                self.em.mov_rax_mem(func_disp);
                self.em.mov_rsp_mem_rax(48); // callee
                self.em.mov_rax_mem(this_disp);
                self.em.mov_rsp_mem_rax(56); // this
                self.em.mov_rsp_mem_imm32(64, 0); // out
                self.em.mov_rax_mem(data_disp);
                self.em.mov_rsp_mem_rax(72); // data_ptr
                self.em.mov_rsp_mem_u32(80, call_idx as u32); // cache_slot
                self.em.mov_rsp_mem_u32(84, u32::from(generic_call)); // want_raw_return
                self.em.mov_rax_imm64(raw_mask as i64);
                self.em.mov_rsp_mem_rax(88); // máscara de Value
                self.em.mov_rax_imm64(bool_mask as i64);
                self.em.mov_rsp_mem_rax(96); // máscara de bool
                let rt = self.runtime_disp();
                self.em.mov_rdx_mem(rt); // rdx = JitRuntime*
                self.em.mov_rax_mem_rdx(16); // runtime.call
                self.em.mov_rcx_mem_rdx(); // rcx = runtime.ctx
                self.em.lea_rdx_rsp(32); // rdx = &request
                self.em.call_rax();
                self.em.test_rax_rax();
                let failed = self.em.jcc_rel32(0x85); // jnz .failed
                // Sucesso: out em rax.
                self.em.mov_rax_rsp_mem(64);
                self.em.add_rsp_imm8(104);
                self.em.pop_rdx();
                self.em.pop_rcx();
                let skip_failed = self.em.jmp_rel32();
                // .failed: restaura rcx/rdx e decide entre deopt e abort.
                let failed_pos = self.em.pos();
                self.em.patch_rel32(failed, failed_pos);
                self.em.cmp_rax_imm8(1);
                let fallback = self.em.jcc_rel32(0x84);
                self.em.cmp_rax_imm8(3);
                let deopt_after = self.em.jcc_rel32(0x84);
                let abort = self.em.jmp_rel32();
                let fallback_pos = self.em.pos();
                self.em.patch_rel32(fallback, fallback_pos);
                self.em.add_rsp_imm8(104);
                self.em.pop_rdx();
                self.em.pop_rcx();
                let fallback_jump = self.em.jmp_rel32();
                self.push_deopt_at_pc(fallback_jump, pc)?;
                let deopt_after_pos = self.em.pos();
                self.em.patch_rel32(deopt_after, deopt_after_pos);
                self.em.mov_rax_rsp_mem(64);
                self.em.add_rsp_imm8(104);
                self.em.pop_rdx();
                self.em.pop_rcx();
                self.em.mov_mem_rax(self.acc_disp());
                self.em.mov_mem0_imm32(JIT_WHOLE_DEOPT_AFTER_CALL as i32);
                self.em.mov_eax_imm32(instruction.next_pc as u32);
                self.em.ret();
                let stack_map = self.stack_map_at_pc(instruction.next_pc)?;
                self.deopt_points.push(DeoptMetadata {
                    guard_id: self.deopt_points.len() as u32,
                    resume_pc: instruction.next_pc as u32,
                    stack_map,
                });
                let abort_pos = self.em.pos();
                self.em.patch_rel32(abort, abort_pos);
                self.em.add_rsp_imm8(104);
                self.em.pop_rdx();
                self.em.pop_rcx();
                let abort_final = self.em.jmp_rel32();
                self.abort_patches.push(abort_final);
                let after = self.em.pos();
                self.em.patch_rel32(skip_failed, after);
                self.em.patch_rel32(fast_done_jmp, after);
                self.clear_name_cache();
                Ok(true)
            }
            LoadTrue | LoadFalse => {
                let value = i32::from(instruction.op == LoadTrue);
                self.em.mov_rax_imm32(value);
                Ok(true)
            }
            StoreReg => {
                if !matches!(acc_in, AccKind::Int | AccKind::Bool | AccKind::Raw) {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                let register = instruction.args[0];
                let disp = self.reg_disp(register)?;
                self.em.mov_mem_rax(disp);
                self.written_regs.insert(register as u16);
                let slot_kind = match acc_in {
                    AccKind::Raw => SlotKind::Value,
                    AccKind::Bool => SlotKind::Bool,
                    _ => SlotKind::Int32,
                };
                self.stack_maps.push(StackMap {
                    bytecode_pc: pc as u32,
                    live_slots: vec![(register as u16, slot_kind)],
                });
                Ok(true)
            }
            Add if acc_in == AccKind::Raw => {
                let right_reg = instruction.args[0];
                let right_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(right_reg as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if right_kind != AccKind::Raw {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                if acc_live {
                    self.em.mov_mem_rax(self.acc_disp());
                }
                let right_disp = self.reg_disp(right_reg)?;
                let runtime_disp = self.runtime_disp();
                self.em.push_rcx();
                self.em.push_rdx();
                self.em.sub_rsp_imm8(88);
                self.em.mov_rsp_mem_rax(40); // right Value (accumulator)
                self.em.mov_rdx_mem(right_disp);
                self.em.mov_rax_rdx();
                self.em.mov_rsp_mem_rax(32); // left Value (register)
                self.em.raw(&[0x31, 0xC0]); // xor eax, eax
                self.em.mov_rsp_mem_rax(48); // output
                self.em.mov_rsp_mem_u32(56, SlotKind::Value as u32);
                self.em.mov_rsp_mem_u32(60, SlotKind::Value as u32);
                self.em.mov_rdx_mem(runtime_disp);
                self.em.mov_rax_mem_rdx(40); // runtime.add
                self.em.mov_rcx_mem_rdx(); // runtime.ctx
                self.em.lea_rdx_rsp(32); // request
                self.em.call_rax();
                self.em.test_rax_rax();
                let failed = self.em.jcc_rel32(0x85);
                self.em.mov_rax_rsp_mem(48);
                self.em.add_rsp_imm8(88);
                self.em.pop_rdx();
                self.em.pop_rcx();
                let done = self.em.jmp_rel32();

                let failed_pos = self.em.pos();
                self.em.patch_rel32(failed, failed_pos);
                self.em.add_rsp_imm8(88);
                self.em.pop_rdx();
                self.em.pop_rcx();
                self.em.cmp_rax_imm8(1);
                let fallback = self.em.jcc_rel32(0x84);
                let abort = self.em.jmp_rel32();
                self.push_deopt_at_pc(fallback, pc)?;
                self.abort_patches.push(abort);
                let after = self.em.pos();
                self.em.patch_rel32(done, after);
                Ok(true)
            }
            Add | Sub | Mul => {
                let left_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(instruction.args[0] as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if acc_in != AccKind::Int || left_kind != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.load_rdx_reg(&instruction)?;
                match instruction.op {
                    Add => self.em.add_rdx_rax(),
                    Sub => self.em.sub_rdx_rax(),
                    _ => self.em.imul_rdx_rax(),
                }
                self.guard_fit_rdx(pc, DeoptRestore::None, acc_in)?;
                self.em.mov_rax_rdx();
                Ok(true)
            }
            Inc | Dec => {
                if acc_in != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.em.mov_rdx_rax();
                if instruction.op == Inc {
                    self.em.add_rdx_imm8(1);
                } else {
                    self.em.sub_rdx_imm8(1);
                }
                self.guard_fit_rdx(pc, DeoptRestore::None, acc_in)?;
                self.em.mov_rax_rdx();
                Ok(true)
            }
            Div | Mod => {
                let left_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(instruction.args[0] as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if acc_in != AccKind::Int || left_kind != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.em.mov_r8_rax(); // r8 = operando direito (acumulador)
                self.em.test_r8_r8();
                let zero = self.em.jcc_rel32(0x84); // jz deopt
                self.push_deopt(zero, pc, DeoptRestore::R8, acc_in)?;
                self.load_rdx_reg(&instruction)?; // rdx = esquerdo
                self.em.cmp_r8_imm8(-1);
                let not_minus_one = self.em.jcc_rel32(0x85); // jne ok
                self.em.cmp_rdx_imm32(i32::MIN);
                let min_overflow = self.em.jcc_rel32(0x84); // je deopt
                self.push_deopt(min_overflow, pc, DeoptRestore::R8, acc_in)?;
                let ok = self.em.pos();
                self.em.patch_rel32(not_minus_one, ok);
                self.em.mov_rax_rdx();
                self.em.cqo();
                self.em.idiv_r8();
                if instruction.op == Div {
                    self.em.test_rdx_rdx();
                    let inexact = self.em.jcc_rel32(0x85); // jnz deopt
                    self.push_deopt(inexact, pc, DeoptRestore::R8, acc_in)?;
                    self.guard_fit_rax(pc, DeoptRestore::R8, acc_in)?;
                } else {
                    self.em.mov_rax_rdx();
                    self.guard_fit_rax(pc, DeoptRestore::R8, acc_in)?;
                }
                Ok(true)
            }
            BitOr | BitXor | BitAnd => {
                let left_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(instruction.args[0] as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if acc_in != AccKind::Int || left_kind != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.load_rdx_reg(&instruction)?;
                match instruction.op {
                    BitOr => self.em.or_rax_rdx(),
                    BitXor => self.em.xor_rax_rdx(),
                    _ => self.em.and_rax_rdx(),
                }
                Ok(true)
            }
            Shl | Shr | Ushr => {
                let left_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(instruction.args[0] as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if acc_in != AccKind::Int || left_kind != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.em.mov_r8_rcx(); // salva ponteiro base
                self.em.mov_r9_rax(); // salva operando direito para deopt
                self.load_rdx_reg(&instruction)?;
                self.em.mov_rax_rdx();
                self.em.mov_ecx_r9d();
                match instruction.op {
                    Shl => self.em.raw(&[0xD3, 0xE0]),
                    Shr => self.em.raw(&[0xD3, 0xF8]),
                    _ => self.em.raw(&[0xD3, 0xE8]),
                }
                if instruction.op == Ushr {
                    self.em.mov_rcx_r8();
                    self.guard_fit_rax(pc, DeoptRestore::R9, acc_in)?;
                } else {
                    // movsxd rax, eax
                    self.em.raw(&[0x48, 0x63, 0xC0]);
                    self.em.mov_rcx_r8();
                }
                Ok(true)
            }
            StrictEq | StrictNe
                if acc_in == AccKind::Raw
                    && self
                        .reg_in
                        .get(index)
                        .and_then(|kinds| kinds.get(instruction.args[0] as usize))
                        == Some(&AccKind::Raw) =>
            {
                if acc_live {
                    self.em.mov_mem_rax(self.acc_disp());
                }
                let left_disp = self.reg_disp(instruction.args[0])?;
                self.em.mov_r8_rax(); // right Value
                self.em.mov_rax_mem(left_disp);
                self.em.push_rcx();
                self.em.push_rdx();
                self.em.sub_rsp_imm8(40);
                self.em.mov_rsp_mem_rax(32); // left Value
                self.em.mov_rdx_mem(self.runtime_disp());
                self.em.mov_rax_mem_rdx(72); // runtime.strict_eq
                self.em.mov_r11_rax();
                self.em.mov_rcx_mem_rdx(); // runtime.ctx
                self.em.mov_rax_rsp_mem(32);
                self.em.mov_rdx_rax();
                self.em.call_r11();
                self.em.add_rsp_imm8(40);
                self.em.pop_rdx();
                self.em.pop_rcx();
                self.em.test_rax_rax();
                self.em.setcc_al(if instruction.op == StrictEq {
                    0x95
                } else {
                    0x94
                });
                Ok(true)
            }
            Lt | Le | Gt | Ge | Eq | Ne | StrictEq | StrictNe => {
                let other_kind = self
                    .reg_in
                    .get(index)
                    .and_then(|kinds| kinds.get(instruction.args[0] as usize))
                    .copied()
                    .unwrap_or(AccKind::Bottom);
                if !matches!(acc_in, AccKind::Int | AccKind::Bool)
                    || !matches!(other_kind, AccKind::Int | AccKind::Bool)
                {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                if matches!(instruction.op, StrictEq | StrictNe) && acc_in != other_kind {
                    self.em.mov_rax_imm32(i32::from(instruction.op == StrictNe));
                    return Ok(true);
                }
                self.load_rdx_reg(&instruction)?;
                self.em.cmp_rdx_rax();
                let cc = match instruction.op {
                    Lt => 0x9C,
                    Le => 0x9E,
                    Gt => 0x9F,
                    Ge => 0x9D,
                    Eq | StrictEq => 0x94,
                    _ => 0x95,
                };
                self.em.setcc_al(cc);
                Ok(true)
            }
            Neg => {
                if acc_in != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.em.test_rax_rax();
                let zero = self.em.jcc_rel32(0x84);
                self.push_deopt(zero, pc, DeoptRestore::None, acc_in)?;
                self.em.mov_rdx_rax();
                self.em.neg_rdx();
                self.guard_fit_rdx(pc, DeoptRestore::None, acc_in)?;
                self.em.mov_rax_rdx();
                Ok(true)
            }
            BitNot => {
                if acc_in != AccKind::Int {
                    return self.exit_or_err(pc, acc_in, acc_live);
                }
                self.em.not_rax();
                Ok(true)
            }
            Pos | ToNumber => match acc_in {
                AccKind::Int | AccKind::Bool => Ok(true),
                _ => self.exit_or_err(pc, acc_in, acc_live),
            },
            Not => match acc_in {
                AccKind::Int | AccKind::Bool => {
                    self.em.test_rax_rax();
                    self.em.setcc_al(0x94);
                    Ok(true)
                }
                AccKind::Raw => {
                    self.em.push_rcx();
                    self.em.push_rdx();
                    self.em.sub_rsp_imm8(40);
                    self.em.mov_rsp_mem_rax(32);
                    self.em.mov_rdx_mem(self.runtime_disp());
                    self.em.mov_rax_mem_rdx(64); // runtime.to_boolean
                    self.em.mov_r11_rax();
                    self.em.mov_rcx_mem_rdx(); // runtime.ctx
                    self.em.mov_rax_rsp_mem(32);
                    self.em.mov_rdx_rax();
                    self.em.call_r11();
                    self.em.add_rsp_imm8(40);
                    self.em.pop_rdx();
                    self.em.pop_rcx();
                    self.em.test_rax_rax();
                    self.em.setcc_al(0x94);
                    Ok(true)
                }
                _ => self.exit_or_err(pc, acc_in, acc_live),
            },
            Jump => {
                let patch = self.em.jmp_rel32();
                let out = acc_out_kind(&instruction, acc_in);
                let target = self.make_fixup(instruction.args[0] as usize, out)?;
                self.jump_fixups.push(JumpFixup { patch, target });
                Ok(false)
            }
            JumpIfFalse | JumpIfTrue => match acc_in {
                AccKind::Int | AccKind::Bool => {
                    self.em.test_rax_rax();
                    let cc = if instruction.op == JumpIfFalse {
                        0x84
                    } else {
                        0x85
                    };
                    let patch = self.em.jcc_rel32(cc);
                    let target = self.make_fixup(instruction.args[0] as usize, acc_in)?;
                    self.jump_fixups.push(JumpFixup { patch, target });
                    Ok(true)
                }
                AccKind::Raw => {
                    self.em.push_rcx();
                    self.em.push_rdx();
                    self.em.sub_rsp_imm8(40);
                    self.em.mov_rsp_mem_rax(32);
                    self.em.mov_rdx_mem(self.runtime_disp());
                    self.em.mov_rax_mem_rdx(64); // runtime.to_boolean
                    self.em.mov_r11_rax();
                    self.em.mov_rcx_mem_rdx(); // runtime.ctx
                    self.em.mov_rax_rsp_mem(32);
                    self.em.mov_rdx_rax();
                    self.em.call_r11();
                    self.em.add_rsp_imm8(40);
                    self.em.pop_rdx();
                    self.em.pop_rcx();
                    self.em.test_rax_rax();
                    let cc = if instruction.op == JumpIfFalse {
                        0x84
                    } else {
                        0x85
                    };
                    let patch = self.em.jcc_rel32(cc);
                    let target = self.make_fixup(instruction.args[0] as usize, acc_in)?;
                    self.jump_fixups.push(JumpFixup { patch, target });
                    Ok(true)
                }
                _ => self.exit_or_err(pc, acc_in, acc_live),
            },
            Return => {
                if !matches!(acc_in, AccKind::Int | AccKind::Bool | AccKind::Raw) {
                    return Err("Return não inteiro usa fallback do interpretador".to_string());
                }
                self.em.raw(&[0x31, 0xD2]); // xor edx, edx (status 0)
                self.em.ret();
                Ok(false)
            }
            other => Err(format!("Opcode {other:?} usa fallback do interpretador")),
        }
    }
}

pub(crate) fn emit_region(
    mut cg: Codegen<'_>,
    speculation: SpeculationPlan,
    opt_summary: OptPassSummary,
) -> Result<CompiledJitFunction, String> {
    let mode = cg.mode;
    let header_acc_live = match mode {
        CompileMode::Osr { header_pc } => cg
            .liveness
            .live_before(header_pc)
            .map(|(_, acc_live)| acc_live)
            .ok_or_else(|| "cabeçalho OSR inválido".to_string())?,
        CompileMode::Whole => false,
    };
    if matches!(mode, CompileMode::Osr { .. }) {
        if header_acc_live {
            cg.em.mov_rax_mem(cg.acc_disp());
        } else {
            cg.em.xor_eax_eax();
        }
    }

    let mut last_falls_through = false;
    let reachable = cg.reachable.clone();
    let uses_runtime = cg.uses_runtime;
    if uses_runtime {
        let rt = cg.runtime_disp();
        cg.em.mov_mem_rdx(rt);
        if let Some(slot) = cg.fn_ctx_slot {
            cg.em.mov_mem_rcx_r9((slot * 8) as i32);
        }
    }
    if let Some(slot) = cg.data_slot {
        cg.em.mov_mem_rcx_r8((slot * 8) as i32);
    }
    cg.clear_name_cache();
    for index in reachable {
        let pc = cg.liveness.instructions[index].pc;
        cg.offsets.insert(pc, cg.em.pos());
        last_falls_through = cg.emit_instruction(index)?;
    }
    if last_falls_through {
        return Err("Fluxo cai no fim do código nativo".to_string());
    }

    let acc_disp = cg.acc_disp();
    let patches = std::mem::take(&mut cg.deopt_patches);
    let mut deopt_offsets: HashMap<(u32, u8, u8), usize> = HashMap::new();
    let mut whole_deopt = None;
    for DeoptPatch { patch, key } in patches {
        match key {
            DeoptKey::Whole => {
                let target = match whole_deopt {
                    Some(offset) => offset,
                    None => {
                        let offset = cg.em.pos();
                        // mov qword [rcx],1; mov edx,1; xor eax,eax; ret
                        cg.em.raw(&[
                            0x48, 0xC7, 0x01, 0x01, 0, 0, 0, 0xBA, 1, 0, 0, 0, 0x31, 0xC0, 0xC3,
                        ]);
                        whole_deopt = Some(offset);
                        offset
                    }
                };
                cg.em.patch_rel32(patch, target);
            }
            DeoptKey::WholeAt { pc } => {
                let target = match deopt_offsets.get(&(pc, 0, 0)) {
                    Some(offset) => *offset,
                    None => {
                        let offset = cg.em.pos();
                        cg.em.mov_mem0_imm32(JIT_WHOLE_DEOPT_AT_PC as i32);
                        cg.em.mov_eax_imm32(pc);
                        cg.em.ret();
                        deopt_offsets.insert((pc, 0, 0), offset);
                        offset
                    }
                };
                cg.em.patch_rel32(patch, target);
            }
            DeoptKey::Osr { pc, restore, kind } => {
                let restore_tag = match restore {
                    DeoptRestore::None => 0,
                    DeoptRestore::R8 => 1,
                    DeoptRestore::R9 => 2,
                };
                let key = (pc, restore_tag, kind);
                let target = match deopt_offsets.get(&key) {
                    Some(offset) => *offset,
                    None => {
                        let offset = cg.em.pos();
                        match restore {
                            DeoptRestore::None => {}
                            DeoptRestore::R8 => cg.em.mov_rax_r8(),
                            DeoptRestore::R9 => cg.em.mov_rax_r9(),
                        }
                        emit_exit_stub(&mut cg.em, pc, kind, acc_disp, true);
                        deopt_offsets.insert(key, offset);
                        offset
                    }
                };
                cg.em.patch_rel32(patch, target);
            }
        }
    }

    let abort_patches = std::mem::take(&mut cg.abort_patches);
    if !abort_patches.is_empty() {
        let offset = cg.em.pos();
        // mov qword ptr [rcx], 2; mov edx, 2; xor eax, eax; ret
        cg.em.raw(&[
            0x48, 0xC7, 0x01, 0x02, 0, 0, 0, 0xBA, 2, 0, 0, 0, 0x31, 0xC0, 0xC3,
        ]);
        for patch in abort_patches {
            cg.em.patch_rel32(patch, offset);
        }
    }

    let fixups = std::mem::take(&mut cg.jump_fixups);
    let mut exit_offsets: HashMap<(usize, u8), usize> = HashMap::new();
    for JumpFixup { patch, target } in fixups {
        let target = match target {
            FixTarget::Pc(pc) => *cg
                .offsets
                .get(&pc)
                .ok_or_else(|| format!("destino de salto {pc} não emitido"))?,
            FixTarget::Exit { pc, kind } => match exit_offsets.get(&(pc, kind)) {
                Some(offset) => *offset,
                None => {
                    let offset = cg.em.pos();
                    emit_exit_stub(&mut cg.em, pc as u32, kind, acc_disp, false);
                    exit_offsets.insert((pc, kind), offset);
                    offset
                }
            },
        };
        cg.em.patch_rel32(patch, target);
    }

    let osr_meta = match mode {
        CompileMode::Whole => None,
        CompileMode::Osr { header_pc } => {
            let (_, acc_live_in) = cg
                .liveness
                .live_before(header_pc)
                .ok_or_else(|| "cabeçalho OSR inválido".to_string())?;
            let liveness = cg
                .liveness
                .instructions
                .iter()
                .enumerate()
                .map(|(index, instruction)| LiveSite {
                    pc: instruction.pc as u32,
                    live_regs: cg.liveness.live_in[index].clone(),
                    acc_live: cg.liveness.acc_live_in[index],
                })
                .collect();
            Some(OsrMeta {
                header_pc: header_pc as u32,
                entry_regs: cg.entry_regs.clone(),
                acc_live_in,
                liveness,
                written_regs: cg.written_regs.iter().copied().collect(),
            })
        }
    };
    let code = ExecutableCode::from_bytes(&cg.em.bytes)?;
    let last_pc = cg
        .liveness
        .instructions
        .iter()
        .rev()
        .find(|instruction| cg.offsets.contains_key(&instruction.pc))
        .map(|instruction| instruction.pc)
        .ok_or_else(|| "função JIT vazia".to_string())?;
    let last_index = cg
        .liveness
        .index_of(last_pc)
        .ok_or_else(|| "Return final ausente no JIT".to_string())?;
    let return_kind = match mode {
        CompileMode::Osr { .. } => SlotKind::Int32,
        CompileMode::Whole => match cg.acc_in[last_index] {
            AccKind::Int => SlotKind::Int32,
            AccKind::Bool => SlotKind::Bool,
            AccKind::Raw => SlotKind::Value,
            _ => return Err("tipo de retorno não suportado pelo JIT".to_string()),
        },
    };
    let data = vec![0i64; cg.call_slots.len() * 5 + cg.name_slots.len() * 2].into_boxed_slice();
    Ok(CompiledJitFunction {
        code,
        register_count: cg.slot_count,
        arg_slots: cg.max_arg,
        arg_kinds: cg.arg_kinds.clone(),
        acc_slot: cg.acc_slot,
        return_kind,
        is_osr: matches!(mode, CompileMode::Osr { .. }),
        uses_runtime,
        uses_property: cg.uses_property,
        data: std::cell::UnsafeCell::new(data),
        osr_meta,
        stack_maps: cg.stack_maps,
        deopt_points: cg.deopt_points,
        osr_entries: Vec::new(),
        speculation,
        opt_summary,
    })
}
