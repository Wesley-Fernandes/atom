//! Testes do loop do interpretador, pilha de frames e raízes de GC (BC-02).

use std::rc::Rc;

use atom_bytecode::{BytecodeBuilder, FunctionInfo, Op};
use atom_gc::RootSet;
use atom_objects::{JsHeap, alloc_string, string_units};
use atom_value::Value;

use crate::{FrameKind, Interpreter, RuntimeError, VmStack};

fn finish(builder: BytecodeBuilder) -> Rc<FunctionInfo> {
    Rc::new(builder.finish(Vec::new()))
}

fn emit_value(builder: &mut BytecodeBuilder, value: Value) {
    if value.is_undefined() {
        builder.emit(Op::LoadUndefined, &[]);
    } else if value.is_null() {
        builder.emit(Op::LoadNull, &[]);
    } else if value == Value::TRUE {
        builder.emit(Op::LoadTrue, &[]);
    } else if value == Value::FALSE {
        builder.emit(Op::LoadFalse, &[]);
    } else {
        let index = builder.number_constant(value.as_f64().expect("número de teste"));
        builder.emit(Op::LoadConst, &[index]);
    }
}

fn eval_binary(op: Op, left: Value, right: Value) -> Value {
    let mut builder = BytecodeBuilder::new("binary");
    let register = builder.alloc_reg();
    emit_value(&mut builder, left);
    builder.emit(Op::StoreReg, &[u32::from(register)]);
    emit_value(&mut builder, right);
    builder.emit(op, &[u32::from(register)]);
    builder.emit(Op::Return, &[]);
    Interpreter::new()
        .run(finish(builder))
        .expect("execução binária")
}

fn sum_one_to_ten() -> Rc<FunctionInfo> {
    let mut builder = BytecodeBuilder::new("sum");
    let sum = builder.alloc_reg();
    let index = builder.alloc_reg();
    let limit = builder.alloc_reg();

    emit_value(&mut builder, Value::from_i32(0));
    builder.emit(Op::StoreReg, &[u32::from(sum)]);
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::StoreReg, &[u32::from(index)]);
    emit_value(&mut builder, Value::from_i32(10));
    builder.emit(Op::StoreReg, &[u32::from(limit)]);

    let loop_start = builder.here();
    builder.emit(Op::LoadReg, &[u32::from(limit)]);
    builder.emit(Op::Le, &[u32::from(index)]);
    let exit_jump = builder.emit_jump(Op::JumpIfFalse);
    builder.emit(Op::LoadReg, &[u32::from(index)]);
    builder.emit(Op::Add, &[u32::from(sum)]);
    builder.emit(Op::StoreReg, &[u32::from(sum)]);
    builder.emit(Op::LoadReg, &[u32::from(index)]);
    builder.emit(Op::Inc, &[]);
    builder.emit(Op::StoreReg, &[u32::from(index)]);
    builder.emit(Op::Jump, &[loop_start as u32]);

    let exit = builder.here();
    builder.patch_jump(exit_jump, exit);
    builder.emit(Op::LoadReg, &[u32::from(sum)]);
    builder.emit(Op::Return, &[]);
    finish(builder)
}

#[test]
fn executes_hand_assembled_loop_and_returns_result() {
    let mut interpreter = Interpreter::new();
    let result = interpreter.run(sum_one_to_ten()).expect("executar soma");
    assert_eq!(result, Value::from_i32(55));
    assert!(interpreter.stack().is_empty());
    assert_eq!(interpreter.stack().used_slots(), 0);
}

#[test]
fn executes_numeric_operators_and_bitwise_shifts() {
    let mut builder = BytecodeBuilder::new("ops");
    let register = builder.alloc_reg();
    emit_value(&mut builder, Value::from_i32(2));
    builder.emit(Op::StoreReg, &[u32::from(register)]);
    emit_value(&mut builder, Value::from_i32(10));
    builder.emit(Op::Pow, &[u32::from(register)]);
    builder.emit(Op::StoreReg, &[u32::from(register)]);
    emit_value(&mut builder, Value::from_i32(7));
    builder.emit(Op::Mod, &[u32::from(register)]);
    builder.emit(Op::StoreReg, &[u32::from(register)]);
    emit_value(&mut builder, Value::from_i32(3));
    builder.emit(Op::Shl, &[u32::from(register)]);
    builder.emit(Op::Return, &[]);

    let result = Interpreter::new()
        .run(finish(builder))
        .expect("operadores numéricos");
    assert_eq!(result, Value::from_i32(16));
}

#[test]
fn executes_unary_operators_and_unsigned_shift() {
    let mut builder = BytecodeBuilder::new("unary");
    builder.emit(Op::LoadFalse, &[]);
    builder.emit(Op::ToNumber, &[]);
    builder.emit(Op::Inc, &[]);
    builder.emit(Op::Dec, &[]);
    builder.emit(Op::Inc, &[]);
    builder.emit(Op::Neg, &[]);
    builder.emit(Op::BitNot, &[]);
    builder.emit(Op::Not, &[]);
    builder.emit(Op::Return, &[]);
    let result = Interpreter::new()
        .run(finish(builder))
        .expect("operadores unários");
    assert_eq!(result, Value::TRUE);

    let mut builder = BytecodeBuilder::new("shift");
    let register = builder.alloc_reg();
    emit_value(&mut builder, Value::from_i32(-8));
    builder.emit(Op::StoreReg, &[u32::from(register)]);
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::Shr, &[u32::from(register)]);
    builder.emit(Op::StoreReg, &[u32::from(register)]);
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::Ushr, &[u32::from(register)]);
    builder.emit(Op::Return, &[]);
    let result = Interpreter::new()
        .run(finish(builder))
        .expect("deslocamentos");
    assert_eq!(result, Value::from_f64(2_147_483_646.0));

    let mut builder = BytecodeBuilder::new("void");
    emit_value(&mut builder, Value::from_i32(42));
    builder.emit(Op::Void, &[]);
    builder.emit(Op::Return, &[]);
    let result = Interpreter::new().run(finish(builder)).expect("void");
    assert_eq!(result, Value::UNDEFINED);
}

#[test]
fn compares_with_strict_and_loose_equality() {
    assert_eq!(
        eval_binary(Op::Eq, Value::TRUE, Value::from_i32(1)),
        Value::TRUE
    );
    assert_eq!(
        eval_binary(Op::StrictEq, Value::TRUE, Value::from_i32(1)),
        Value::FALSE
    );
    assert_eq!(
        eval_binary(Op::Ne, Value::NULL, Value::UNDEFINED),
        Value::FALSE
    );
    assert_eq!(
        eval_binary(Op::StrictNe, Value::TRUE, Value::from_i32(1)),
        Value::TRUE
    );
    assert_eq!(
        eval_binary(Op::StrictEq, Value::from_f64(-0.0), Value::from_i32(0)),
        Value::TRUE
    );
    assert_eq!(
        eval_binary(
            Op::StrictEq,
            Value::from_f64(f64::NAN),
            Value::from_f64(f64::NAN),
        ),
        Value::FALSE
    );
    assert_eq!(
        eval_binary(Op::Ne, Value::from_f64(f64::NAN), Value::from_f64(f64::NAN)),
        Value::TRUE
    );
    assert_eq!(
        eval_binary(Op::Lt, Value::from_i32(1), Value::from_i32(2)),
        Value::TRUE
    );
    assert_eq!(
        eval_binary(Op::Ge, Value::from_i32(1), Value::from_i32(2)),
        Value::FALSE
    );
    assert_eq!(
        eval_binary(Op::Add, Value::from_f64(1.5), Value::from_f64(2.5)),
        Value::from_i32(4)
    );
    assert_eq!(
        eval_binary(Op::Div, Value::from_i32(1), Value::from_i32(0)),
        Value::from_f64(f64::INFINITY)
    );
    assert_eq!(
        eval_binary(Op::Sub, Value::from_i32(5), Value::from_i32(8)),
        Value::from_i32(-3)
    );
    assert_eq!(
        eval_binary(Op::Mul, Value::from_i32(6), Value::from_i32(7)),
        Value::from_i32(42)
    );
}

#[test]
fn jumps_on_truthiness_and_nullishness() {
    let mut builder = BytecodeBuilder::new("nullish");
    builder.emit(Op::LoadNull, &[]);
    let nullish = builder.emit_jump(Op::JumpIfNullish);
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::Return, &[]);
    let target = builder.here();
    builder.patch_jump(nullish, target);
    emit_value(&mut builder, Value::from_i32(2));
    let not_undefined = builder.emit_jump(Op::JumpIfNotUndefined);
    emit_value(&mut builder, Value::from_i32(3));
    builder.emit(Op::Return, &[]);
    let target = builder.here();
    builder.patch_jump(not_undefined, target);
    builder.emit(Op::Return, &[]);
    let result = Interpreter::new()
        .run(finish(builder))
        .expect("saltos nullish");
    assert_eq!(result, Value::from_i32(2));

    let mut builder = BytecodeBuilder::new("truthy");
    builder.emit(Op::LoadTrue, &[]);
    let taken = builder.emit_jump(Op::JumpIfTrue);
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::Return, &[]);
    let target = builder.here();
    builder.patch_jump(taken, target);
    builder.emit(Op::Return, &[]);
    let result = Interpreter::new()
        .run(finish(builder))
        .expect("salto verdadeiro");
    assert_eq!(result, Value::TRUE);

    let mut builder = BytecodeBuilder::new("falsy");
    emit_value(&mut builder, Value::from_f64(f64::NAN));
    let taken = builder.emit_jump(Op::JumpIfFalse);
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::Return, &[]);
    let target = builder.here();
    builder.patch_jump(taken, target);
    emit_value(&mut builder, Value::from_i32(2));
    builder.emit(Op::Return, &[]);
    let result = Interpreter::new()
        .run(finish(builder))
        .expect("salto falso");
    assert_eq!(result, Value::from_i32(2));
}

#[test]
fn falls_off_the_end_with_undefined() {
    let mut builder = BytecodeBuilder::new("fallthrough");
    emit_value(&mut builder, Value::from_i32(42));
    let result = Interpreter::new()
        .run(finish(builder))
        .expect("fim do código");
    assert_eq!(result, Value::UNDEFINED);
}

#[test]
fn rejects_invalid_bytecode_and_unwinds_runtime_errors() {
    let mut builder = BytecodeBuilder::new("invalid");
    builder.emit(Op::LoadReg, &[0]);
    let error = Interpreter::new()
        .run(finish(builder))
        .expect_err("registrador inválido");
    assert!(matches!(error, RuntimeError::InvalidBytecode(_)));

    let mut builder = BytecodeBuilder::new("string");
    let constant = builder.string_constant("texto");
    builder.emit(Op::LoadConst, &[constant]);
    builder.emit(Op::Return, &[]);
    let mut interpreter = Interpreter::new();
    let result = interpreter.run(finish(builder)).expect("string constante");
    let units = string_units(interpreter.heap(), result).expect("string do heap");
    assert_eq!(String::from_utf16(&units).expect("UTF-16"), "texto");
    assert!(interpreter.stack().is_empty());

    let mut builder = BytecodeBuilder::new("throw");
    builder.emit(Op::Throw, &[]);
    let error = interpreter
        .run(finish(builder))
        .expect_err("throw sem tratamento");
    assert!(matches!(error, RuntimeError::Uncaught { .. }));
    assert!(interpreter.stack().is_empty());

    assert_eq!(
        interpreter.run(sum_one_to_ten()).expect("próxima execução"),
        Value::from_i32(55)
    );
}

#[test]
fn rejects_run_with_frames_already_stacked() {
    let mut builder = BytecodeBuilder::new("one");
    emit_value(&mut builder, Value::from_i32(1));
    builder.emit(Op::Return, &[]);
    let function = finish(builder);
    let mut interpreter = Interpreter::new();
    interpreter
        .stack_mut()
        .push(function.clone(), None)
        .expect("frame manual");
    assert_eq!(
        interpreter.run(function.clone()),
        Err(RuntimeError::StackNotEmpty)
    );
    interpreter.stack_mut().clear();
    assert_eq!(
        interpreter.run(function).expect("pilha limpa"),
        Value::from_i32(1)
    );
}

#[test]
fn stack_tracks_frames_slots_and_limits() {
    let mut builder = BytecodeBuilder::new("two_regs");
    builder.alloc_regs(2);
    let function = finish(builder);
    let mut stack = VmStack::with_limits(RootSet::new(), 2, 100);
    assert!(stack.is_empty());
    let first = stack.push(function.clone(), None).expect("frame 1");
    let frame = stack.top().expect("topo");
    assert_eq!(frame.function().name, "two_regs");
    assert_eq!(frame.kind(), FrameKind::Interpreter);
    assert_eq!(frame.pc(), 0);
    assert_eq!(frame.caller(), None);
    assert_eq!(frame.slot_count(), 3);
    assert_eq!(frame.accumulator(), Value::UNDEFINED);
    assert_eq!(frame.register(0), Some(Value::UNDEFINED));
    assert_eq!(frame.register(2), None);
    frame.set_accumulator(Value::TRUE);
    assert_eq!(frame.accumulator(), Value::TRUE);
    assert!(frame.set_register(1, Value::from_i32(7)));
    assert_eq!(frame.register(1), Some(Value::from_i32(7)));
    assert!(!frame.set_register(2, Value::TRUE));
    stack.top_mut().expect("topo mutável").set_pc(4);
    assert_eq!(stack.top().expect("topo").pc(), 4);

    let second = stack.push(function.clone(), Some(first)).expect("frame 2");
    assert_eq!(stack.depth(), 2);
    assert_eq!(stack.used_slots(), 6);
    assert_eq!(stack.top().expect("topo").caller(), Some(first));
    assert_eq!(
        stack.push(function.clone(), Some(second)),
        Err(RuntimeError::StackOverflow)
    );
    assert_eq!(stack.depth(), 2);

    drop(stack.pop().expect("remover frame 2"));
    assert_eq!(stack.depth(), 1);
    assert_eq!(stack.used_slots(), 3);
    drop(stack.pop().expect("remover frame 1"));
    assert!(stack.is_empty());
    assert_eq!(stack.used_slots(), 0);

    let mut limited = VmStack::with_limits(RootSet::new(), 10, 5);
    limited
        .push(function.clone(), None)
        .expect("3 slots cabem em 5");
    assert_eq!(
        limited.push(function, None),
        Err(RuntimeError::StackOverflow)
    );
    assert_eq!(limited.depth(), 1);
    assert_eq!(limited.used_slots(), 3);
    limited.clear();
    assert_eq!(limited.used_slots(), 0);
}

#[test]
fn frame_slots_keep_heap_values_alive_until_popped() {
    let mut heap = JsHeap::new();
    let roots = heap.roots();
    let mut stack = VmStack::new(roots, 4);
    let mut builder = BytecodeBuilder::new("rooted");
    builder.alloc_reg();
    stack.push(finish(builder), None).expect("empilhar frame");
    let value = alloc_string(&mut heap, &[u16::from(b'x')]).expect("alocar string");
    let id = value.as_cell().expect("célula de string");
    assert!(stack.top().expect("topo").set_register(0, value));

    let stats = heap.collect();
    assert_eq!(stats.live, 1);
    assert!(heap.is_alive(id));

    drop(stack.pop());
    let stats = heap.collect();
    assert_eq!(stats.live, 0);
    assert_eq!(stats.freed, 1);
    assert!(!heap.is_alive(id));
}

#[test]
fn opt01_opt02_opt03_profiler_ic_and_int32_fast_path() {
    let fn_info = atom_compiler::compile_expression(
        "(function sum(n) { let s = 0; for (let i = 0; i < n; i++) { s = s + i; } return s; })(100)",
    )
    .unwrap();
    let mut interp = Interpreter::new();
    interp.profiler_mut().enabled = true;
    let val = interp.run(fn_info).unwrap();
    assert_eq!(val.as_f64().unwrap(), 4950.0);

    let hot = interp.profiler().hot_functions(5);
    assert!(!hot.is_empty());
    assert!(
        interp
            .profiler()
            .format_report(5)
            .contains("Hot functions report:")
    );

    // OPT-02: PropertyIc e CallIc
    let mut ic = crate::PropertyIc::Uninitialized;
    let mut shapes = atom_objects::ShapeTable::new();
    let s1 = atom_objects::ShapeId::ROOT;
    let (s2, _, _) = shapes
        .insert_key(s1, &atom_objects::PropertyKey::from_utf8("x"))
        .unwrap();
    ic.update(s1, 3);
    assert_eq!(ic.lookup(s1), Some(3));
    ic.update(s2, 5);
    assert_eq!(ic.lookup(s2), Some(5));
}
