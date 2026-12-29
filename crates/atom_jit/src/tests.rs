use atom_bytecode::{BytecodeBuilder, Constant, Op};

use crate::{JitCompiler, JitExecOutcome};

#[test]
fn opt05_wx_jit_baseline_win64_executes_native_code() {
    // Monta função: r0 = 10; acc = 32; acc = r0 + acc; return acc (=> 42)
    let mut b = BytecodeBuilder::new("jit_add");
    let c10 = b.add_constant(Constant::Number(10.0));
    let c32 = b.add_constant(Constant::Number(32.0));
    let r0 = b.alloc_regs(1);
    b.emit(Op::LoadConst, &[c10]);
    b.emit(Op::StoreReg, &[u32::from(r0)]);
    b.emit(Op::LoadConst, &[c32]);
    b.emit(Op::Add, &[u32::from(r0)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    assert!(!compiled.stack_maps.is_empty());
    assert!(!compiled.deopt_points.is_empty());
    assert!(compiled.speculation.all_int32_arithmetic);

    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Returned(42)
    );
}

#[test]
fn opt08_opt09_opt10_force_deopt_speculation_and_inlining() {
    let mut b = BytecodeBuilder::new("jit_mul_sub");
    let c6 = b.add_constant(Constant::Number(6.0));
    let c7 = b.add_constant(Constant::Number(7.0));
    let c2 = b.add_constant(Constant::Number(2.0));
    let r0 = b.alloc_regs(1);
    b.emit(Op::LoadConst, &[c6]);
    b.emit(Op::StoreReg, &[u32::from(r0)]);
    b.emit(Op::LoadConst, &[c7]);
    b.emit(Op::Mul, &[u32::from(r0)]); // 42
    b.emit(Op::StoreReg, &[u32::from(r0)]);
    b.emit(Op::LoadConst, &[c2]);
    b.emit(Op::Sub, &[u32::from(r0)]); // 42 - 2 = 40
    b.emit(Op::Inc, &[]); // 41
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    // Modo normal
    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Returned(41)
    );

    // OPT-08: modo que força desotimização
    let jit_deopt = JitCompiler::with_force_deopt(true);
    assert!(matches!(
        jit_deopt.execute(&compiled, &mut regs),
        JitExecOutcome::Deopt { .. }
    ));

    // OPT-10: summary de inlining e escape analysis
    let summary = jit.run_inline_and_escape_pass(&info);
    assert_eq!(summary.inlined_calls, 0);
}

#[test]
fn opt06_differential_fuzz_deterministic_expressions() {
    // Fuzzing determinístico comparando JIT nativo com modelo de referência
    let jit = JitCompiler::new();
    let mut seed = 0x1234_5678_9ABC_DEF0u64;
    for _ in 0..32 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a = ((seed >> 32) as i32) % 1000;
        let b_val = ((seed >> 16) as i32) % 1000;

        let mut builder = BytecodeBuilder::new("fuzz");
        let ca = builder.add_constant(Constant::Number(f64::from(a)));
        let cb = builder.add_constant(Constant::Number(f64::from(b_val)));
        let r0 = builder.alloc_regs(1);
        builder.emit(Op::LoadConst, &[ca]);
        builder.emit(Op::StoreReg, &[u32::from(r0)]);
        builder.emit(Op::LoadConst, &[cb]);
        builder.emit(Op::Add, &[u32::from(r0)]);
        builder.emit(Op::Return, &[]);
        let info = builder.finish(vec![]);

        let compiled = jit.compile_baseline(&info).unwrap();
        let mut regs = vec![0i64; compiled.register_count];
        assert_eq!(
            jit.execute(&compiled, &mut regs),
            JitExecOutcome::Returned(i64::from(a) + i64::from(b_val))
        );
    }
}

#[test]
fn opt05_load_arg_reads_argument_slots() {
    let mut b = BytecodeBuilder::new("jit_args");
    let r0 = b.alloc_regs(1);
    b.emit(Op::LoadArg, &[0]);
    b.emit(Op::StoreReg, &[u32::from(r0)]);
    b.emit(Op::LoadArg, &[1]);
    b.emit(Op::Add, &[u32::from(r0)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    regs[2] = 20;
    regs[3] = 22;
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Returned(42)
    );
    assert_eq!(regs[0], 0);
}

#[test]
fn opt05_overflow_sets_deopt_flag() {
    let mut b = BytecodeBuilder::new("jit_overflow");
    let c = b.add_constant(Constant::Number(2_147_483_647.0));
    let r0 = b.alloc_regs(1);
    b.emit(Op::LoadConst, &[c]);
    b.emit(Op::StoreReg, &[u32::from(r0)]);
    b.emit(Op::Mul, &[u32::from(r0)]);
    b.emit(Op::Mul, &[u32::from(r0)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Returned(0)
    );
    assert_eq!(regs[0], 1);
}

#[test]
fn jit_extended_loop_div_mod_and_ushr() {
    let mut b = BytecodeBuilder::new("jit_loop");
    let sum = b.alloc_reg();
    let i = b.alloc_reg();
    let c0 = b.add_constant(Constant::Number(0.0));
    let c1 = b.add_constant(Constant::Number(1.0));
    let c10 = b.add_constant(Constant::Number(10.0));
    b.emit(Op::LoadConst, &[c0]);
    b.emit(Op::StoreReg, &[u32::from(sum)]);
    b.emit(Op::LoadConst, &[c1]);
    b.emit(Op::StoreReg, &[u32::from(i)]);
    let header = b.here();
    b.emit(Op::LoadConst, &[c10]);
    b.emit(Op::Le, &[u32::from(i)]);
    let exit = b.emit_jump(Op::JumpIfFalse);
    b.emit(Op::LoadReg, &[u32::from(i)]);
    b.emit(Op::Add, &[u32::from(sum)]);
    b.emit(Op::StoreReg, &[u32::from(sum)]);
    b.emit(Op::LoadReg, &[u32::from(i)]);
    b.emit(Op::Inc, &[]);
    b.emit(Op::StoreReg, &[u32::from(i)]);
    b.emit(Op::Jump, &[header as u32]);
    let after = b.here();
    b.patch_jump(exit, after);
    b.emit(Op::LoadReg, &[u32::from(sum)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Returned(55)
    );
    assert_eq!(regs[0], 0);

    let mut b = BytecodeBuilder::new("jit_ops");
    let r0 = b.alloc_reg();
    let r1 = b.alloc_reg();
    let r2 = b.alloc_reg();
    let c20 = b.add_constant(Constant::Number(20.0));
    let c4 = b.add_constant(Constant::Number(4.0));
    let c3 = b.add_constant(Constant::Number(3.0));
    b.emit(Op::LoadConst, &[c20]);
    b.emit(Op::StoreReg, &[u32::from(r0)]);
    b.emit(Op::LoadConst, &[c4]);
    b.emit(Op::StoreReg, &[u32::from(r1)]);
    b.emit(Op::LoadConst, &[c3]);
    b.emit(Op::StoreReg, &[u32::from(r2)]);
    b.emit(Op::LoadReg, &[u32::from(r1)]);
    b.emit(Op::Div, &[u32::from(r0)]);
    b.emit(Op::StoreReg, &[u32::from(r1)]);
    b.emit(Op::LoadReg, &[u32::from(r2)]);
    b.emit(Op::Mod, &[u32::from(r0)]);
    b.emit(Op::StoreReg, &[u32::from(r2)]);
    b.emit(Op::LoadReg, &[u32::from(r2)]);
    b.emit(Op::Ushr, &[u32::from(r0)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Returned(5)
    );
}

#[test]
fn jit_osr_loop_exits_restores_accumulator_and_result() {
    let mut b = BytecodeBuilder::new("jit_osr_loop");
    let sum = b.alloc_reg();
    let i = b.alloc_reg();
    let c0 = b.add_constant(Constant::Number(0.0));
    let c1 = b.add_constant(Constant::Number(1.0));
    let c10 = b.add_constant(Constant::Number(10.0));
    b.emit(Op::LoadConst, &[c0]);
    b.emit(Op::StoreReg, &[u32::from(sum)]);
    b.emit(Op::LoadConst, &[c1]);
    b.emit(Op::StoreReg, &[u32::from(i)]);
    let header = b.here();
    b.emit(Op::LoadConst, &[c10]);
    b.emit(Op::Le, &[u32::from(i)]);
    let exit = b.emit_jump(Op::JumpIfFalse);
    b.emit(Op::LoadReg, &[u32::from(i)]);
    b.emit(Op::Add, &[u32::from(sum)]);
    b.emit(Op::StoreReg, &[u32::from(sum)]);
    b.emit(Op::LoadReg, &[u32::from(i)]);
    b.emit(Op::Inc, &[]);
    b.emit(Op::StoreReg, &[u32::from(i)]);
    b.emit(Op::Jump, &[header as u32]);
    let after = b.here();
    b.patch_jump(exit, after);
    b.emit(Op::LoadReg, &[u32::from(sum)]);
    let return_pc = b.here();
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_osr(&info, header).unwrap();
    assert!(compiled.is_osr);
    let mut regs = vec![0i64; compiled.register_count];
    regs[1] = 0;
    regs[2] = 1;
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::OsrExit {
            resume_pc: return_pc as u32,
            value_kind: crate::ExitValueKind::Int32,
            deoptimized: false,
        }
    );
    assert_eq!(regs[1], 55);
    assert_eq!(regs[2], 11);
    assert_eq!(regs[compiled.acc_slot], 55);
}

#[test]
fn jit_osr_deopts_on_inexact_division_and_restores_accumulator() {
    let mut b = BytecodeBuilder::new("jit_osr_div");
    let right = b.alloc_reg();
    let left = b.alloc_reg();
    let header = b.here();
    b.emit(Op::LoadReg, &[u32::from(right)]);
    let div_pc = b.here();
    b.emit(Op::Div, &[u32::from(left)]);
    b.emit(Op::Jump, &[header as u32]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_osr(&info, header).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    regs[1] = 2;
    regs[2] = 7;
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::OsrExit {
            resume_pc: div_pc as u32,
            value_kind: crate::ExitValueKind::Int32,
            deoptimized: true,
        }
    );
    assert_eq!(regs[compiled.acc_slot], 2);
}

#[test]
fn jit_osr_add_overflow_deopts_and_restores_accumulator() {
    let mut b = BytecodeBuilder::new("jit_osr_add_overflow");
    let right = b.alloc_reg();
    let left = b.alloc_reg();
    let header = b.here();
    b.emit(Op::LoadReg, &[u32::from(right)]);
    let add_pc = b.here();
    b.emit(Op::Add, &[u32::from(left)]);
    b.emit(Op::Jump, &[header as u32]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_osr(&info, header).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    regs[1] = i64::from(i32::MAX);
    regs[2] = 1;
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::OsrExit {
            resume_pc: add_pc as u32,
            value_kind: crate::ExitValueKind::Int32,
            deoptimized: true,
        }
    );
    assert_eq!(regs[compiled.acc_slot], i64::from(i32::MAX));
}

#[test]
fn jit_osr_ushr_deopts_when_result_exceeds_i32() {
    let mut b = BytecodeBuilder::new("jit_osr_ushr");
    let value = b.alloc_reg();
    let c0 = b.add_constant(Constant::Number(0.0));
    let header = b.here();
    b.emit(Op::LoadConst, &[c0]);
    let ushr_pc = b.here();
    b.emit(Op::Ushr, &[u32::from(value)]);
    b.emit(Op::Jump, &[header as u32]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_osr(&info, header).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    regs[1] = -1;
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::OsrExit {
            resume_pc: ushr_pc as u32,
            value_kind: crate::ExitValueKind::Int32,
            deoptimized: true,
        }
    );
    assert_eq!(regs[compiled.acc_slot], 0);
}

#[test]
fn jit_osr_exits_on_unsupported_opcode_without_deopt() {
    let mut b = BytecodeBuilder::new("jit_osr_unsupported");
    let r0 = b.alloc_reg();
    let name = b.add_constant(Constant::string("x"));
    let header = b.here();
    b.emit(Op::LoadReg, &[u32::from(r0)]);
    let exit_jump = b.emit_jump(Op::JumpIfFalse);
    b.emit(Op::Jump, &[header as u32]);
    let unsupported_pc = b.here();
    b.patch_jump(exit_jump, unsupported_pc);
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_osr(&info, header).unwrap();
    let mut regs = vec![0i64; compiled.register_count];
    regs[1] = 0;
    assert_eq!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::OsrExit {
            resume_pc: unsupported_pc as u32,
            value_kind: crate::ExitValueKind::None,
            deoptimized: false,
        }
    );
}

#[repr(C)]
struct MockCtx {
    outcome: u64,
    calls: u32,
    resolves: u32,
    cache_name: bool,
}

unsafe extern "C" fn mock_resolve(
    ctx: *mut std::ffi::c_void,
    fn_ctx: u64,
    index: u32,
    cache_entry: *mut i64,
) -> i64 {
    let ctx = unsafe { &mut *(ctx as *mut MockCtx) };
    ctx.resolves += 1;
    assert_eq!(index, 0);
    if ctx.cache_name && !cache_entry.is_null() {
        unsafe {
            cache_entry.write(fn_ctx.wrapping_add(1) as i64);
            cache_entry.add(1).write(0x1234);
        }
    }
    0x1234
}

unsafe extern "C" fn mock_call(
    ctx: *mut std::ffi::c_void,
    request: *mut crate::JitCallRequest,
) -> u64 {
    let ctx = unsafe { &mut *(ctx as *mut MockCtx) };
    ctx.calls += 1;
    let req = unsafe { &mut *request };
    if ctx.outcome != 0 {
        if ctx.outcome == crate::JIT_CALL_DEOPT_AFTER {
            req.out = atom_value::Value::UNDEFINED.to_bits() as i64;
        }
        return ctx.outcome;
    }
    assert_eq!(req.callee, 0x1234);
    assert_eq!(req.this, atom_value::Value::UNDEFINED.to_bits());
    let args = unsafe {
        std::slice::from_raw_parts(
            (req.regs as *const u8).add(req.first_arg_disp as usize) as *const i64,
            req.argc as usize,
        )
    };
    let mut sum = 0i64;
    for arg in args {
        sum += *arg;
    }
    req.out = sum + 100;
    crate::JIT_CALL_OK
}

unsafe extern "C" fn mock_get_prop(
    _ctx: *mut std::ffi::c_void,
    request: *mut crate::JitGetPropRequest,
) -> u64 {
    let request = unsafe { &mut *request };
    request.out = atom_value::Value::from_i32(7).to_bits() as i64;
    crate::JIT_CALL_OK
}

unsafe extern "C" fn mock_add(
    _ctx: *mut std::ffi::c_void,
    request: *mut crate::JitAddRequest,
) -> u64 {
    let request = unsafe { &mut *request };
    request.out = atom_value::Value::from_i32(11).to_bits() as i64;
    crate::JIT_CALL_OK
}

unsafe extern "C" fn mock_set_prop(
    _ctx: *mut std::ffi::c_void,
    _request: *mut crate::JitSetPropRequest,
) -> u64 {
    crate::JIT_CALL_OK
}

unsafe extern "C" fn mock_load_const(
    _ctx: *mut std::ffi::c_void,
    _fn_ctx: u64,
    _index: u32,
) -> i64 {
    0
}

unsafe extern "C" fn mock_to_boolean(_ctx: *mut std::ffi::c_void, value: u64) -> u64 {
    u64::from(value != atom_value::Value::UNDEFINED.to_bits())
}

unsafe extern "C" fn mock_strict_eq(_ctx: *mut std::ffi::c_void, left: u64, right: u64) -> u64 {
    u64::from(left == right)
}

#[test]
fn jit_whole_call_uses_runtime_and_passes_int_args() {
    let mut b = BytecodeBuilder::new("jit_call");
    let name = b.add_constant(Constant::string("inc"));
    let r_fn = b.alloc_reg();
    let r_this = b.alloc_reg();
    let r_arg = b.alloc_reg();
    b.emit(Op::LoadArg, &[0]);
    b.emit(Op::StoreReg, &[u32::from(r_arg)]);
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::StoreReg, &[u32::from(r_fn)]);
    b.emit(Op::LoadUndefined, &[]);
    b.emit(Op::StoreReg, &[u32::from(r_this)]);
    b.emit(
        Op::Call,
        &[u32::from(r_fn), u32::from(r_this), u32::from(r_arg), 1, 0],
    );
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    assert!(compiled.uses_runtime);

    let mut host = MockCtx {
        outcome: 0,
        calls: 0,
        resolves: 0,
        cache_name: true,
    };
    let runtime = crate::JitRuntime {
        ctx: (&mut host as *mut MockCtx).cast(),
        resolve_name: mock_resolve,
        call: mock_call,
        stack_limit: 0,
        get_prop: mock_get_prop,
        add: mock_add,
        set_prop: mock_set_prop,
        load_const: mock_load_const,
        to_boolean: mock_to_boolean,
        strict_eq: mock_strict_eq,
    };
    let mut regs = vec![0i64; compiled.register_count];
    regs[compiled.acc_slot - compiled.arg_slots] = 5; // LoadArg 0
    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(105)
    );
    assert_eq!(host.calls, 1);
    assert_eq!(regs[0], 0);

    unsafe {
        (*(runtime.ctx as *mut MockCtx)).outcome = crate::JIT_CALL_DEOPT_AFTER;
    }
    assert!(matches!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::DeoptAfterCall { .. }
    ));
    assert_eq!(
        regs[compiled.acc_slot],
        atom_value::Value::UNDEFINED.to_bits() as i64
    );
    assert_eq!(host.calls, 2);

    // Sem runtime: não executa.
    assert!(matches!(
        jit.execute(&compiled, &mut regs),
        JitExecOutcome::Unsupported(_)
    ));

    // Fallback (status 1) e abort (status 2) gravam a flag correspondente.
    unsafe {
        (*(runtime.ctx as *mut MockCtx)).outcome = crate::JIT_CALL_FALLBACK;
    }
    assert!(matches!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::DeoptAtPc { .. }
    ));
    assert_eq!(regs[0], crate::JIT_WHOLE_DEOPT_AT_PC);

    unsafe {
        (*(runtime.ctx as *mut MockCtx)).outcome = crate::JIT_CALL_ABORT;
    }
    let _ = jit.execute_with_runtime(&compiled, &mut regs, &runtime);
    assert_eq!(regs[0], crate::JIT_WHOLE_ABORT);
}

#[test]
fn jit_whole_get_prop_uses_feedback_runtime_helper() {
    let mut b = BytecodeBuilder::new("jit_get_prop");
    let object_name = b.add_constant(Constant::string("object"));
    let key = b.string_constant("value");
    let feedback = b.alloc_feedback();
    let object = b.alloc_reg();
    b.emit(Op::LoadName, &[object_name]);
    b.emit(Op::StoreReg, &[u32::from(object)]);
    b.emit(Op::GetProp, &[u32::from(object), key, u32::from(feedback)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    assert!(compiled.uses_property);
    assert!(compiled.uses_runtime);

    let mut host = MockCtx {
        outcome: 0,
        calls: 0,
        resolves: 0,
        cache_name: true,
    };
    let runtime = crate::JitRuntime {
        ctx: (&mut host as *mut MockCtx).cast(),
        resolve_name: mock_resolve,
        call: mock_call,
        stack_limit: 0,
        get_prop: mock_get_prop,
        add: mock_add,
        set_prop: mock_set_prop,
        load_const: mock_load_const,
        to_boolean: mock_to_boolean,
        strict_eq: mock_strict_eq,
    };
    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(atom_value::Value::from_i32(7).to_bits() as i64)
    );
    assert_eq!(host.resolves, 1);
}

#[test]
fn jit_whole_string_add_uses_runtime_helper() {
    let mut b = BytecodeBuilder::new("jit_string_add");
    let name = b.add_constant(Constant::string("text"));
    let left = b.alloc_reg();
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::StoreReg, &[u32::from(left)]);
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::Add, &[u32::from(left)]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    assert!(compiled.uses_runtime);
    assert_eq!(compiled.return_kind, crate::SlotKind::Value);

    let mut host = MockCtx {
        outcome: 0,
        calls: 0,
        resolves: 0,
        cache_name: true,
    };
    let runtime = crate::JitRuntime {
        ctx: (&mut host as *mut MockCtx).cast(),
        resolve_name: mock_resolve,
        call: mock_call,
        stack_limit: 0,
        get_prop: mock_get_prop,
        add: mock_add,
        set_prop: mock_set_prop,
        load_const: mock_load_const,
        to_boolean: mock_to_boolean,
        strict_eq: mock_strict_eq,
    };
    let mut regs = vec![0i64; compiled.register_count];
    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(atom_value::Value::from_i32(11).to_bits() as i64)
    );
}

#[test]
fn jit_call_runtime_pointer_survives_arithmetic() {
    let mut b = BytecodeBuilder::new("f12");
    let name = b.add_constant(Constant::string("g"));
    let c1 = b.add_constant(Constant::Number(1.0));
    let r0 = b.alloc_regs(5);
    let regs_idx = |offset: u32| u32::from(r0) + offset;
    b.emit(Op::LoadArg, &[0]);
    b.emit(Op::StoreReg, &[regs_idx(0)]);
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::StoreReg, &[regs_idx(1)]);
    b.emit(Op::LoadUndefined, &[]);
    b.emit(Op::StoreReg, &[regs_idx(2)]);
    b.emit(Op::LoadReg, &[regs_idx(0)]);
    b.emit(Op::StoreReg, &[regs_idx(4)]);
    b.emit(Op::LoadConst, &[c1]);
    b.emit(Op::Sub, &[regs_idx(4)]);
    b.emit(Op::StoreReg, &[regs_idx(3)]);
    b.emit(Op::Call, &[regs_idx(1), regs_idx(2), regs_idx(3), 1, 0]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);
    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut host = MockCtx {
        outcome: 0,
        calls: 0,
        resolves: 0,
        cache_name: true,
    };
    let runtime = crate::JitRuntime {
        ctx: (&mut host as *mut MockCtx).cast(),
        resolve_name: mock_resolve,
        call: mock_call,
        stack_limit: 0,
        get_prop: mock_get_prop,
        add: mock_add,
        set_prop: mock_set_prop,
        load_const: mock_load_const,
        to_boolean: mock_to_boolean,
        strict_eq: mock_strict_eq,
    };
    let mut regs = vec![0i64; compiled.register_count];
    regs[compiled.acc_slot - compiled.arg_slots] = 5;
    // mock_call soma 100
    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(104)
    );
}

#[test]
fn jit_load_name_caches_bindings_until_next_execution() {
    let mut b = BytecodeBuilder::new("jit_load_name_cache");
    let name = b.add_constant(Constant::string("value"));
    let seven = b.add_constant(Constant::Number(7.0));
    let zero = b.add_constant(Constant::Number(0.0));
    let one = b.add_constant(Constant::Number(1.0));
    let r_flag = b.alloc_reg();
    b.emit(Op::LoadConst, &[one]);
    b.emit(Op::StoreReg, &[u32::from(r_flag)]);
    let loop_pc = b.here();
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::LoadReg, &[u32::from(r_flag)]);
    let done_jump = b.emit_jump(Op::JumpIfFalse);
    b.emit(Op::LoadConst, &[zero]);
    b.emit(Op::StoreReg, &[u32::from(r_flag)]);
    b.emit(Op::Jump, &[loop_pc as u32]);
    let done_pc = b.here();
    b.patch_jump(done_jump, done_pc);
    b.emit(Op::LoadConst, &[seven]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut host = MockCtx {
        outcome: 0,
        calls: 0,
        resolves: 0,
        cache_name: true,
    };
    let runtime = crate::JitRuntime {
        ctx: (&mut host as *mut MockCtx).cast(),
        resolve_name: mock_resolve,
        call: mock_call,
        stack_limit: 0,
        get_prop: mock_get_prop,
        add: mock_add,
        set_prop: mock_set_prop,
        load_const: mock_load_const,
        to_boolean: mock_to_boolean,
        strict_eq: mock_strict_eq,
    };
    let mut regs = vec![0i64; compiled.register_count];

    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(7)
    );
    assert_eq!(host.resolves, 1);

    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(7)
    );
    assert_eq!(host.resolves, 2);

    host.cache_name = false;
    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(7)
    );
    assert_eq!(host.resolves, 4);
}

#[test]
fn jit_call_invalidates_load_name_cache() {
    let mut b = BytecodeBuilder::new("jit_load_name_call_invalidation");
    let name = b.add_constant(Constant::string("value"));
    let zero = b.add_constant(Constant::Number(0.0));
    let one = b.add_constant(Constant::Number(1.0));
    let seven = b.add_constant(Constant::Number(7.0));
    let r_flag = b.alloc_reg();
    let r_fn = b.alloc_reg();
    let r_this = b.alloc_reg();
    b.emit(Op::LoadConst, &[one]);
    b.emit(Op::StoreReg, &[u32::from(r_flag)]);
    let loop_pc = b.here();
    b.emit(Op::LoadName, &[name]);
    b.emit(Op::StoreReg, &[u32::from(r_fn)]);
    b.emit(Op::LoadUndefined, &[]);
    b.emit(Op::StoreReg, &[u32::from(r_this)]);
    b.emit(
        Op::Call,
        &[u32::from(r_fn), u32::from(r_this), u32::from(r_fn), 0, 0],
    );
    b.emit(Op::LoadReg, &[u32::from(r_flag)]);
    let done_jump = b.emit_jump(Op::JumpIfFalse);
    b.emit(Op::LoadConst, &[zero]);
    b.emit(Op::StoreReg, &[u32::from(r_flag)]);
    b.emit(Op::Jump, &[loop_pc as u32]);
    let done_pc = b.here();
    b.patch_jump(done_jump, done_pc);
    b.emit(Op::LoadConst, &[seven]);
    b.emit(Op::Return, &[]);
    let info = b.finish(vec![]);

    let jit = JitCompiler::new();
    let compiled = jit.compile_baseline(&info).unwrap();
    let mut host = MockCtx {
        outcome: 0,
        calls: 0,
        resolves: 0,
        cache_name: true,
    };
    let runtime = crate::JitRuntime {
        ctx: (&mut host as *mut MockCtx).cast(),
        resolve_name: mock_resolve,
        call: mock_call,
        stack_limit: 0,
        get_prop: mock_get_prop,
        add: mock_add,
        set_prop: mock_set_prop,
        load_const: mock_load_const,
        to_boolean: mock_to_boolean,
        strict_eq: mock_strict_eq,
    };
    let mut regs = vec![0i64; compiled.register_count];

    assert_eq!(
        jit.execute_with_runtime(&compiled, &mut regs, &runtime),
        JitExecOutcome::Returned(7)
    );
    assert_eq!(host.resolves, 2);
    assert_eq!(host.calls, 2);
}
