use std::rc::Rc;

use crate::*;

#[test]
fn builds_and_disassembles_simple_function() {
    let mut builder = BytecodeBuilder::new("add");
    let a = builder.string_constant("a");
    let b = builder.string_constant("b");
    builder.emit(Op::LoadName, &[a]);
    let reg = builder.alloc_reg();
    builder.emit(Op::StoreReg, &[u32::from(reg)]);
    builder.emit(Op::LoadName, &[b]);
    builder.emit(Op::Add, &[u32::from(reg)]);
    builder.emit(Op::Return, &[]);
    assert_eq!(builder.here(), 17);
    let function = builder.finish(Vec::new());
    assert_eq!(verify(&function), Ok(()));
    let text = disassemble(&function);
    assert!(text.contains("function add regs=1"));
    assert!(text.contains("LoadName #0 ; \"a\""));
    assert!(text.contains("Add"));
    assert_eq!(function.position(0), Some((1, 1)));
}

#[test]
fn jumps_encode_absolute_byte_offsets() {
    let mut builder = BytecodeBuilder::new("jump");
    let jump = builder.emit_jump(Op::Jump);
    builder.emit(Op::LoadTrue, &[]);
    let target = builder.here();
    builder.patch_jump(jump, target);
    builder.emit(Op::Return, &[]);
    let function = builder.finish(Vec::new());
    assert_eq!(verify(&function), Ok(()));
    let (op, values, len) = decode_instruction(&function.code, 0).expect("instrução");
    assert_eq!(op, Op::Jump);
    assert_eq!(values[0] as usize, target);
    assert_eq!(len, 5);
    let text = disassemble(&function);
    assert!(text.contains(&format!("Jump @{target}")));
    assert!(text.contains("0005 LoadTrue"));
}

#[test]
fn verify_rejects_invalid_operands() {
    let mut builder = BytecodeBuilder::new("bad");
    builder.emit(Op::LoadConst, &[7]);
    let function = builder.finish(Vec::new());
    assert!(verify(&function).is_err());

    let mut builder = BytecodeBuilder::new("bad-jump");
    builder.emit(Op::Jump, &[3]);
    let function = builder.finish(Vec::new());
    assert!(verify(&function).is_err());

    let mut builder = BytecodeBuilder::new("bad-reg");
    builder.emit(Op::LoadReg, &[0]);
    let function = builder.finish(Vec::new());
    assert!(verify(&function).is_err());

    let mut builder = BytecodeBuilder::new("bad-fb");
    let reg = builder.alloc_reg();
    builder.emit(Op::GetElem, &[u32::from(reg), u32::from(reg), 1]);
    let function = builder.finish(Vec::new());
    assert!(verify(&function).is_err());
}

#[test]
fn nested_functions_and_exceptions_are_disassembled() {
    let mut inner = BytecodeBuilder::new("inner");
    inner.emit(Op::LoadNull, &[]);
    inner.emit(Op::Return, &[]);
    let inner = Rc::new(inner.finish(Vec::new()));

    let mut outer = BytecodeBuilder::new("outer");
    outer.add_function(inner);
    let closure = outer.alloc_reg();
    outer.emit(Op::CreateClosure, &[0]);
    outer.emit(Op::StoreReg, &[u32::from(closure)]);
    outer.emit(Op::Yield, &[]);
    outer.emit(Op::Return, &[]);
    let jumps = outer.emit_jump(Op::JumpIfFalse);
    outer.patch_jump(jumps, outer.here());
    let handler = outer.here() as u32;
    let function = outer.finish(vec![ExceptionEntry {
        start: 0,
        end: 8,
        handler,
        env_depth: 1,
    }]);
    assert_eq!(verify(&function), Ok(()));
    let text = disassemble(&function);
    assert!(text.contains("function outer"));
    assert!(text.contains("CreateClosure #0 ; inner"));
    assert!(text.contains("function inner"));
    assert!(text.contains(&format!("exception [0..8) -> {handler} env=1")));
    assert!(handler > 0);
}

#[test]
fn constant_pool_deduplicates() {
    let mut builder = BytecodeBuilder::new("consts");
    let first = builder.string_constant("x");
    let second = builder.string_constant("x");
    let number = builder.number_constant(1.5);
    assert_eq!(first, second);
    assert_eq!(number, 1);
    assert_eq!(builder.constants.len(), 2);
    assert_eq!(Constant::string("x").to_string(), "\"x\"");
    assert_eq!(escape_utf16(&[0x41, 0xD800]), "\"A\\ud800\"");
}
