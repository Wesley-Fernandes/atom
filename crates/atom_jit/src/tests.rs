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
