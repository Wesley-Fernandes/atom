//! Testes do loop do interpretador, pilha de frames e raízes de GC (BC-02).

use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use atom_bytecode::{BytecodeBuilder, FunctionInfo, Op};
use atom_gc::RootSet;
use atom_objects::{JsHeap, alloc_string, string_units};
use atom_value::Value;

use crate::{FrameKind, Interpreter, RuntimeError, VmStack};

static JIT_CALL_EFFECTS: AtomicUsize = AtomicUsize::new(0);

fn jit_call_effect(
    _host: &mut dyn atom_objects::BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, atom_objects::HostError> {
    JIT_CALL_EFFECTS.fetch_add(1, Ordering::Relaxed);
    Ok(Value::UNDEFINED)
}

fn jit_call_identity(
    _host: &mut dyn atom_objects::BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, atom_objects::HostError> {
    Ok(args.first().copied().unwrap_or(Value::UNDEFINED))
}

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
fn jit_reads_feedback_cached_integer_property() {
    let mut interpreter = Interpreter::new();
    let object =
        crate::object::alloc_object_value(&mut interpreter.runtime).expect("aloca objeto de teste");
    let global = interpreter.runtime.global_object;
    let key = atom_objects::PropertyKey::from_utf16(&"value".encode_utf16().collect::<Vec<_>>());
    let global_key =
        atom_objects::PropertyKey::from_utf16(&"jitObject".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(&mut interpreter.runtime, object, &key, Value::from_i32(42))
        .expect("define propriedade");
    crate::object::define_own_data(&mut interpreter.runtime, global, &global_key, object)
        .expect("define objeto global");

    let mut builder = BytecodeBuilder::new("jit_property");
    let name = builder.string_constant("jitObject");
    let property = builder.string_constant("value");
    let feedback = builder.alloc_feedback();
    let object_reg = builder.alloc_reg();
    builder.emit(Op::LoadName, &[name]);
    builder.emit(Op::StoreReg, &[u32::from(object_reg)]);
    builder.emit(
        Op::GetProp,
        &[u32::from(object_reg), property, u32::from(feedback)],
    );
    builder.emit(Op::Return, &[]);
    let function = Rc::new(builder.finish(vec![]));

    assert_eq!(
        interpreter
            .run(function.clone())
            .expect("executa com deopt"),
        Value::from_i32(42)
    );
    assert_eq!(
        interpreter
            .run(function.clone())
            .expect("executa JIT aquecido"),
        Value::from_i32(42)
    );
    let replacement = crate::object::alloc_object_value(&mut interpreter.runtime)
        .expect("aloca objeto de nova shape");
    let extra_key =
        atom_objects::PropertyKey::from_utf16(&"extra".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(
        &mut interpreter.runtime,
        replacement,
        &extra_key,
        Value::from_i32(1),
    )
    .expect("define propriedade extra");
    crate::object::define_own_data(
        &mut interpreter.runtime,
        replacement,
        &key,
        Value::from_i32(84),
    )
    .expect("define valor de nova shape");
    crate::object::define_own_data(&mut interpreter.runtime, global, &global_key, replacement)
        .expect("substitui objeto global");
    assert_eq!(
        interpreter
            .run(function.clone())
            .expect("deopt em shape diferente"),
        Value::from_i32(84)
    );
    let text = interpreter
        .runtime
        .intern_units(&"jit-string".encode_utf16().collect::<Vec<_>>())
        .expect("cria string");
    crate::object::define_own_data(&mut interpreter.runtime, replacement, &key, text)
        .expect("altera tipo da propriedade");
    assert_eq!(
        interpreter.run(function).expect("retorna string pelo JIT"),
        text
    );
    assert_eq!(interpreter.jit_stats().executed, 2);
    assert_eq!(interpreter.jit_stats().fallbacks, 2);
    assert!(interpreter.ic_table().prop_misses > 0);
    assert_eq!(interpreter.ic_table().prop_hits, 2);
}

#[test]
fn jit_specializes_object_arguments_and_uses_cached_property() {
    let mut interpreter = Interpreter::new();
    let object = crate::object::alloc_object_value(&mut interpreter.runtime).expect("aloca objeto");
    let global = interpreter.runtime.global_object;
    let value_key =
        atom_objects::PropertyKey::from_utf16(&"value".encode_utf16().collect::<Vec<_>>());
    let object_name =
        atom_objects::PropertyKey::from_utf16(&"jitArgument".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(
        &mut interpreter.runtime,
        object,
        &value_key,
        Value::from_i32(42),
    )
    .expect("define propriedade");
    crate::object::define_own_data(&mut interpreter.runtime, global, &object_name, object)
        .expect("define argumento global");

    let mut child = BytecodeBuilder::new("jit_read_argument_property");
    let property = child.string_constant("value");
    let property_feedback = child.alloc_feedback();
    let object_reg = child.alloc_reg();
    child.emit(Op::LoadArg, &[0]);
    child.emit(Op::StoreReg, &[u32::from(object_reg)]);
    child.emit(
        Op::GetProp,
        &[
            u32::from(object_reg),
            property,
            u32::from(property_feedback),
        ],
    );
    child.emit(Op::Return, &[]);
    let child = Rc::new(child.finish(vec![]));

    let mut parent = BytecodeBuilder::new("call_jit_read_argument_property");
    let child_index = parent.add_function(child);
    let object_name = parent.string_constant("jitArgument");
    let call_feedback = parent.alloc_feedback();
    let callee_reg = parent.alloc_reg();
    let this_reg = parent.alloc_reg();
    let arg_reg = parent.alloc_reg();
    parent.emit(Op::CreateClosure, &[child_index]);
    parent.emit(Op::StoreReg, &[u32::from(callee_reg)]);
    parent.emit(Op::LoadUndefined, &[]);
    parent.emit(Op::StoreReg, &[u32::from(this_reg)]);
    parent.emit(Op::LoadName, &[object_name]);
    parent.emit(Op::StoreReg, &[u32::from(arg_reg)]);
    parent.emit(
        Op::Call,
        &[
            u32::from(callee_reg),
            u32::from(this_reg),
            u32::from(arg_reg),
            1,
            u32::from(call_feedback),
        ],
    );
    parent.emit(
        Op::Call,
        &[
            u32::from(callee_reg),
            u32::from(this_reg),
            u32::from(arg_reg),
            1,
            u32::from(call_feedback),
        ],
    );
    parent.emit(Op::Return, &[]);
    let parent = Rc::new(parent.finish(vec![]));

    assert_eq!(
        interpreter
            .run(parent)
            .expect("chama a função especializada"),
        Value::from_i32(42)
    );
    assert_eq!(
        interpreter.jit_stats().executed,
        1,
        "JIT stats after string constant: {:?}",
        interpreter.jit_stats()
    );
    assert!(interpreter.jit_stats().fallbacks >= 1);
}

#[test]
fn jit_generic_call_preserves_object_arguments_and_return_value() {
    let mut interpreter = Interpreter::new();
    let identity = atom_objects::BuiltinHost::register_native(
        &mut interpreter,
        "jitIdentity",
        1,
        false,
        jit_call_identity,
    )
    .expect("registra identidade nativa");
    let object = crate::object::alloc_object_value(&mut interpreter.runtime).expect("aloca objeto");
    let global = interpreter.runtime.global_object;
    crate::object::define_own_data(
        &mut interpreter.runtime,
        global,
        &atom_objects::PropertyKey::from_utf16(&"jitIdentity".encode_utf16().collect::<Vec<_>>()),
        identity,
    )
    .expect("define identidade global");
    crate::object::define_own_data(
        &mut interpreter.runtime,
        global,
        &atom_objects::PropertyKey::from_utf16(
            &"jitIdentityArgument".encode_utf16().collect::<Vec<_>>(),
        ),
        object,
    )
    .expect("define argumento global");

    let mut builder = BytecodeBuilder::new("jit_generic_call");
    let function_name = builder.string_constant("jitIdentity");
    let object_name = builder.string_constant("jitIdentityArgument");
    let feedback = builder.alloc_feedback();
    let function_reg = builder.alloc_reg();
    let this_reg = builder.alloc_reg();
    let argument_reg = builder.alloc_reg();
    builder.emit(Op::LoadName, &[function_name]);
    builder.emit(Op::StoreReg, &[u32::from(function_reg)]);
    builder.emit(Op::LoadUndefined, &[]);
    builder.emit(Op::StoreReg, &[u32::from(this_reg)]);
    builder.emit(Op::LoadName, &[object_name]);
    builder.emit(Op::StoreReg, &[u32::from(argument_reg)]);
    builder.emit(
        Op::Call,
        &[
            u32::from(function_reg),
            u32::from(this_reg),
            u32::from(argument_reg),
            1,
            u32::from(feedback),
        ],
    );
    builder.emit(Op::Return, &[]);

    assert_eq!(
        interpreter
            .run(finish(builder))
            .expect("executa chamada genérica"),
        object
    );
    assert_eq!(
        interpreter.jit_stats().executed,
        1,
        "JIT stats after string constant: {:?}",
        interpreter.jit_stats()
    );
    assert_eq!(interpreter.jit_stats().fallbacks, 0);
}

#[test]
fn jit_generic_script_call_preserves_value_semantics() {
    let mut interpreter = Interpreter::new();
    let mut identity_builder = BytecodeBuilder::new("jit_script_identity");
    identity_builder.emit(Op::LoadArg, &[0]);
    identity_builder.emit(Op::Return, &[]);
    let identity = Rc::new(identity_builder.finish(vec![]));

    let mut closure_builder = BytecodeBuilder::new("create_jit_script_identity");
    let identity_index = closure_builder.add_function(identity);
    closure_builder.emit(Op::CreateClosure, &[identity_index]);
    closure_builder.emit(Op::Return, &[]);
    let identity = interpreter
        .run(finish(closure_builder))
        .expect("cria identidade JavaScript");
    let global = interpreter.runtime.global_object;
    crate::object::define_own_data(
        &mut interpreter.runtime,
        global,
        &atom_objects::PropertyKey::from_utf16(
            &"jitScriptIdentity".encode_utf16().collect::<Vec<_>>(),
        ),
        identity,
    )
    .expect("define identidade JavaScript");

    let mut builder = BytecodeBuilder::new("jit_generic_script_call");
    let function_name = builder.string_constant("jitScriptIdentity");
    let feedback = builder.alloc_feedback();
    let function_reg = builder.alloc_reg();
    let this_reg = builder.alloc_reg();
    let argument_reg = builder.alloc_reg();
    builder.emit(Op::LoadName, &[function_name]);
    builder.emit(Op::StoreReg, &[u32::from(function_reg)]);
    builder.emit(Op::LoadUndefined, &[]);
    builder.emit(Op::StoreReg, &[u32::from(this_reg)]);
    builder.emit(Op::LoadTrue, &[]);
    builder.emit(Op::StoreReg, &[u32::from(argument_reg)]);
    builder.emit(
        Op::Call,
        &[
            u32::from(function_reg),
            u32::from(this_reg),
            u32::from(argument_reg),
            1,
            u32::from(feedback),
        ],
    );
    builder.emit(Op::Return, &[]);

    let fallbacks_before = interpreter.jit_stats().fallbacks;
    assert_eq!(
        interpreter
            .run(finish(builder))
            .expect("executa chamada genérica"),
        Value::TRUE
    );
    assert_eq!(
        interpreter.jit_stats().executed,
        1,
        "caller should execute natively while the nested script frame stays interpreted"
    );
    assert_eq!(interpreter.jit_stats().fallbacks, fallbacks_before);
}

#[test]
fn jit_materializes_string_constants_and_branches_on_value_truthiness() {
    let mut interpreter = Interpreter::new();
    let string_builder = {
        let mut builder = BytecodeBuilder::new("jit_string_constant");
        let value = builder.string_constant("jit-value");
        builder.emit(Op::LoadConst, &[value]);
        builder.emit(Op::Return, &[]);
        builder
    };
    let string = interpreter
        .run(finish(string_builder))
        .expect("materializa constante string no JIT");
    assert_eq!(
        string_units(&interpreter.runtime.heap, string).expect("lê string"),
        "jit-value".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        interpreter.jit_stats().executed,
        1,
        "JIT stats after string constant: {:?}",
        interpreter.jit_stats()
    );

    let object =
        crate::object::alloc_object_value(&mut interpreter.runtime).expect("aloca truthy object");
    let global = interpreter.runtime.global_object;
    crate::object::define_own_data(
        &mut interpreter.runtime,
        global,
        &atom_objects::PropertyKey::from_utf16(
            &"jitTruthyObject".encode_utf16().collect::<Vec<_>>(),
        ),
        object,
    )
    .expect("define objeto truthy");
    let mut builder = BytecodeBuilder::new("jit_generic_truthiness");
    let name = builder.string_constant("jitTruthyObject");
    builder.emit(Op::LoadName, &[name]);
    let false_branch = builder.emit_jump(Op::JumpIfFalse);
    builder.emit(Op::LoadTrue, &[]);
    builder.emit(Op::Return, &[]);
    let false_pc = builder.here();
    builder.patch_jump(false_branch, false_pc);
    builder.emit(Op::LoadFalse, &[]);
    builder.emit(Op::Return, &[]);
    assert_eq!(
        interpreter.run(finish(builder)).expect("testa truthiness"),
        Value::TRUE
    );
    assert_eq!(interpreter.jit_stats().executed, 2);
}

#[test]
fn jit_uses_runtime_strict_equality_for_values() {
    let mut interpreter = Interpreter::new();
    let object = crate::object::alloc_object_value(&mut interpreter.runtime)
        .expect("aloca objeto de comparação");
    let global = interpreter.runtime.global_object;
    for name in ["jitStrictLeft", "jitStrictRight"] {
        crate::object::define_own_data(
            &mut interpreter.runtime,
            global,
            &atom_objects::PropertyKey::from_utf16(&name.encode_utf16().collect::<Vec<_>>()),
            object,
        )
        .expect("define valores da comparação");
    }

    let mut builder = BytecodeBuilder::new("jit_strict_equal_values");
    let left_name = builder.string_constant("jitStrictLeft");
    let right_name = builder.string_constant("jitStrictRight");
    let left = builder.alloc_reg();
    builder.emit(Op::LoadName, &[left_name]);
    builder.emit(Op::StoreReg, &[u32::from(left)]);
    builder.emit(Op::LoadName, &[right_name]);
    builder.emit(Op::StrictEq, &[u32::from(left)]);
    builder.emit(Op::Return, &[]);
    assert_eq!(
        interpreter
            .run(finish(builder))
            .expect("compara Values no JIT"),
        Value::TRUE
    );
    assert_eq!(interpreter.jit_stats().executed, 1);
}

#[test]
fn jit_resumes_after_non_int_call_without_repeating_side_effects() {
    JIT_CALL_EFFECTS.store(0, Ordering::Relaxed);
    let mut interpreter = Interpreter::new();
    let native = atom_objects::BuiltinHost::register_native(
        &mut interpreter,
        "jitCallEffect",
        0,
        false,
        jit_call_effect,
    )
    .expect("register host native");
    let global = interpreter.runtime.global_object;
    let native_key = atom_objects::PropertyKey::from_utf8("jitCallEffect");
    crate::object::define_own_data(&mut interpreter.runtime, global, &native_key, native)
        .expect("define native global");

    let mut builder = BytecodeBuilder::new("jit_call_non_int_result");
    let name = builder.string_constant("jitCallEffect");
    let function = builder.alloc_reg();
    let this = builder.alloc_reg();
    let feedback = builder.alloc_feedback();
    builder.emit(Op::LoadName, &[name]);
    builder.emit(Op::StoreReg, &[u32::from(function)]);
    builder.emit(Op::LoadUndefined, &[]);
    builder.emit(Op::StoreReg, &[u32::from(this)]);
    builder.emit(
        Op::Call,
        &[
            u32::from(function),
            u32::from(this),
            u32::from(function),
            0,
            u32::from(feedback),
        ],
    );
    builder.emit(Op::Return, &[]);
    let function = finish(builder);

    assert_eq!(
        interpreter.run(function).expect("execute call and resume"),
        Value::UNDEFINED
    );
    assert_eq!(JIT_CALL_EFFECTS.load(Ordering::Relaxed), 1);
    assert_eq!(interpreter.jit_stats().executed, 1);
    assert_eq!(interpreter.jit_stats().fallbacks, 0);
}

#[test]
fn jit_concatenates_feedback_loaded_strings() {
    let mut interpreter = Interpreter::new();
    let object = crate::object::alloc_object_value(&mut interpreter.runtime)
        .expect("aloca objeto de strings");
    let left = interpreter
        .runtime
        .intern_units(&"hello ".encode_utf16().collect::<Vec<_>>())
        .expect("cria string esquerda");
    let right = interpreter
        .runtime
        .intern_units(&"jit".encode_utf16().collect::<Vec<_>>())
        .expect("cria string direita");
    let left_key =
        atom_objects::PropertyKey::from_utf16(&"left".encode_utf16().collect::<Vec<_>>());
    let right_key =
        atom_objects::PropertyKey::from_utf16(&"right".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(&mut interpreter.runtime, object, &left_key, left)
        .expect("define string esquerda");
    crate::object::define_own_data(&mut interpreter.runtime, object, &right_key, right)
        .expect("define string direita");
    let global = interpreter.runtime.global_object;
    let global_key =
        atom_objects::PropertyKey::from_utf16(&"jitStrings".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(&mut interpreter.runtime, global, &global_key, object)
        .expect("define objeto global");

    let mut builder = BytecodeBuilder::new("jit_string_add");
    let name = builder.string_constant("jitStrings");
    let left_name = builder.string_constant("left");
    let right_name = builder.string_constant("right");
    let left_feedback = builder.alloc_feedback();
    let right_feedback = builder.alloc_feedback();
    let object_reg = builder.alloc_reg();
    let left_reg = builder.alloc_reg();
    builder.emit(Op::LoadName, &[name]);
    builder.emit(Op::StoreReg, &[u32::from(object_reg)]);
    builder.emit(
        Op::GetProp,
        &[u32::from(object_reg), left_name, u32::from(left_feedback)],
    );
    builder.emit(Op::StoreReg, &[u32::from(left_reg)]);
    builder.emit(
        Op::GetProp,
        &[u32::from(object_reg), right_name, u32::from(right_feedback)],
    );
    builder.emit(Op::Add, &[u32::from(left_reg)]);
    builder.emit(Op::Return, &[]);
    let function = Rc::new(builder.finish(vec![]));

    assert!(interpreter.run(function.clone()).is_ok());
    let result = interpreter.run(function).expect("executa concatenação JIT");
    let units = string_units(interpreter.heap(), result).expect("string de retorno");
    assert_eq!(String::from_utf16(&units).expect("UTF-16"), "hello jit");
    assert_eq!(interpreter.jit_stats().executed, 1);
    assert_eq!(interpreter.jit_stats().fallbacks, 1);
}

#[test]
fn jit_writes_feedback_cached_property() {
    let mut interpreter = Interpreter::new();
    let object = crate::object::alloc_object_value(&mut interpreter.runtime)
        .expect("aloca objeto de escrita");
    let key = atom_objects::PropertyKey::from_utf16(&"value".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(&mut interpreter.runtime, object, &key, Value::from_i32(1))
        .expect("define valor inicial");
    let global = interpreter.runtime.global_object;
    let global_key =
        atom_objects::PropertyKey::from_utf16(&"jitWritable".encode_utf16().collect::<Vec<_>>());
    crate::object::define_own_data(&mut interpreter.runtime, global, &global_key, object)
        .expect("define objeto global");

    let mut builder = BytecodeBuilder::new("jit_set_prop");
    let name = builder.string_constant("jitWritable");
    let property = builder.string_constant("value");
    let feedback = builder.alloc_feedback();
    let object_reg = builder.alloc_reg();
    let nine = builder.number_constant(9.0);
    builder.emit(Op::LoadName, &[name]);
    builder.emit(Op::StoreReg, &[u32::from(object_reg)]);
    builder.emit(Op::LoadConst, &[nine]);
    builder.emit(
        Op::SetProp,
        &[u32::from(object_reg), property, u32::from(feedback)],
    );
    builder.emit(Op::Return, &[]);
    let function = Rc::new(builder.finish(vec![]));

    assert_eq!(
        interpreter
            .run(function.clone())
            .expect("fallback e aquecimento do cache"),
        Value::from_i32(9)
    );
    assert_eq!(
        interpreter.run(function).expect("escrita JIT"),
        Value::from_i32(9)
    );
    assert_eq!(
        atom_objects::object_get(
            interpreter.heap(),
            &interpreter.runtime.shapes,
            object,
            &key
        ),
        Some(Value::from_i32(9))
    );
    assert_eq!(interpreter.jit_stats().executed, 1);
    assert_eq!(interpreter.jit_stats().fallbacks, 1);
}

#[test]
fn jit_disables_function_after_repeated_fallbacks() {
    let mut child_builder = BytecodeBuilder::new("jit_raw_add");
    child_builder.param_count = 2;
    child_builder.has_env = false;
    child_builder.uses_arguments = false;
    let left = child_builder.alloc_reg();
    child_builder.emit(Op::LoadArg, &[0]);
    child_builder.emit(Op::StoreReg, &[u32::from(left)]);
    child_builder.emit(Op::LoadArg, &[1]);
    child_builder.emit(Op::Add, &[u32::from(left)]);
    child_builder.emit(Op::Return, &[]);
    let child = Rc::new(child_builder.finish(vec![]));

    let mut parent = BytecodeBuilder::new("jit_raw_add_caller");
    let child_index = parent.add_function(child);
    let feedback = parent.alloc_feedback();
    let callee = parent.alloc_reg();
    let this = parent.alloc_reg();
    let first = parent.alloc_reg();
    let second = parent.alloc_reg();
    let left_number = parent.number_constant(1.5);
    let right_number = parent.number_constant(2.5);
    parent.emit(Op::CreateClosure, &[child_index]);
    parent.emit(Op::StoreReg, &[u32::from(callee)]);
    parent.emit(Op::LoadUndefined, &[]);
    parent.emit(Op::StoreReg, &[u32::from(this)]);
    for _ in 0..10 {
        parent.emit(Op::LoadConst, &[left_number]);
        parent.emit(Op::StoreReg, &[u32::from(first)]);
        parent.emit(Op::LoadConst, &[right_number]);
        parent.emit(Op::StoreReg, &[u32::from(second)]);
        parent.emit(
            Op::Call,
            &[
                u32::from(callee),
                u32::from(this),
                u32::from(first),
                2,
                u32::from(feedback),
            ],
        );
    }
    parent.emit(Op::Return, &[]);
    let parent = Rc::new(parent.finish(vec![]));

    let mut interpreter = Interpreter::new();
    let result = interpreter.run(parent).expect("soma com deopt repetido");
    assert_eq!(result.as_f64().ok(), Some(4.0));
    let stats = interpreter.jit_stats();
    // Uma falha do chamador (CreateClosure) e quatro do filho antes de
    // desligar o JIT para ele; as chamadas seguintes rodam interpretadas.
    assert_eq!(stats.fallbacks, 5, "{stats:?}");
    assert_eq!(stats.executed, 0, "{stats:?}");
}

#[test]
fn jit_recompilation_is_bounded_when_argument_types_alternate() {
    let mut child_builder = BytecodeBuilder::new("jit_alternating_arg");
    child_builder.param_count = 2;
    child_builder.has_env = false;
    child_builder.uses_arguments = false;
    child_builder.emit(Op::LoadArg, &[0]);
    child_builder.emit(Op::LoadArg, &[1]);
    child_builder.emit(Op::Return, &[]);
    let child = Rc::new(child_builder.finish(vec![]));

    let mut parent = BytecodeBuilder::new("jit_alternating_caller");
    let child_index = parent.add_function(child);
    let number = parent.number_constant(7.0);
    let text = parent.string_constant("alternating");
    let feedback = parent.alloc_feedback();
    let callee = parent.alloc_reg();
    let this = parent.alloc_reg();
    let first = parent.alloc_reg();
    let second = parent.alloc_reg();
    parent.emit(Op::CreateClosure, &[child_index]);
    parent.emit(Op::StoreReg, &[u32::from(callee)]);
    parent.emit(Op::LoadUndefined, &[]);
    parent.emit(Op::StoreReg, &[u32::from(this)]);
    parent.emit(Op::LoadConst, &[number]);
    parent.emit(Op::StoreReg, &[u32::from(first)]);
    for index in 0..1_000u32 {
        parent.emit(Op::LoadConst, &[if index % 2 == 0 { number } else { text }]);
        parent.emit(Op::StoreReg, &[u32::from(second)]);
        parent.emit(
            Op::Call,
            &[
                u32::from(callee),
                u32::from(this),
                u32::from(first),
                2,
                u32::from(feedback),
            ],
        );
    }
    parent.emit(Op::Return, &[]);
    let parent = Rc::new(parent.finish(vec![]));

    let mut interpreter = Interpreter::new();
    let result = interpreter
        .run(parent)
        .expect("chama função alternando tipos");
    let units = string_units(interpreter.heap(), result).expect("retorno string");
    assert_eq!(String::from_utf16(&units).expect("UTF-16"), "alternating");
    let stats = interpreter.jit_stats();
    assert!(stats.compile_attempts <= 3, "recompilou demais: {stats:?}");
    assert!(stats.compiled <= 3, "compilações demais: {stats:?}");
}

#[test]
fn jit_alternating_types_keep_correct_results() {
    let mut child_builder = BytecodeBuilder::new("jit_alternating_result");
    child_builder.param_count = 2;
    child_builder.has_env = false;
    child_builder.uses_arguments = false;
    child_builder.emit(Op::LoadArg, &[0]);
    child_builder.emit(Op::LoadArg, &[1]);
    child_builder.emit(Op::Return, &[]);
    let child = Rc::new(child_builder.finish(vec![]));

    let mut number_caller = BytecodeBuilder::new("call_with_number");
    let child_index = number_caller.add_function(child.clone());
    let number = number_caller.number_constant(11.0);
    let feedback = number_caller.alloc_feedback();
    let callee = number_caller.alloc_reg();
    let this = number_caller.alloc_reg();
    let first = number_caller.alloc_reg();
    let second = number_caller.alloc_reg();
    number_caller.emit(Op::CreateClosure, &[child_index]);
    number_caller.emit(Op::StoreReg, &[u32::from(callee)]);
    number_caller.emit(Op::LoadUndefined, &[]);
    number_caller.emit(Op::StoreReg, &[u32::from(this)]);
    number_caller.emit(Op::LoadConst, &[number]);
    number_caller.emit(Op::StoreReg, &[u32::from(first)]);
    number_caller.emit(Op::LoadConst, &[number]);
    number_caller.emit(Op::StoreReg, &[u32::from(second)]);
    number_caller.emit(
        Op::Call,
        &[
            u32::from(callee),
            u32::from(this),
            u32::from(first),
            2,
            u32::from(feedback),
        ],
    );
    number_caller.emit(Op::Return, &[]);
    let number_caller = Rc::new(number_caller.finish(vec![]));

    let mut text_caller = BytecodeBuilder::new("call_with_string");
    let child_index = text_caller.add_function(child);
    let number = text_caller.number_constant(11.0);
    let text = text_caller.string_constant("alternating-result");
    let feedback = text_caller.alloc_feedback();
    let callee = text_caller.alloc_reg();
    let this = text_caller.alloc_reg();
    let first = text_caller.alloc_reg();
    let second = text_caller.alloc_reg();
    text_caller.emit(Op::CreateClosure, &[child_index]);
    text_caller.emit(Op::StoreReg, &[u32::from(callee)]);
    text_caller.emit(Op::LoadUndefined, &[]);
    text_caller.emit(Op::StoreReg, &[u32::from(this)]);
    text_caller.emit(Op::LoadConst, &[number]);
    text_caller.emit(Op::StoreReg, &[u32::from(first)]);
    text_caller.emit(Op::LoadConst, &[text]);
    text_caller.emit(Op::StoreReg, &[u32::from(second)]);
    text_caller.emit(
        Op::Call,
        &[
            u32::from(callee),
            u32::from(this),
            u32::from(first),
            2,
            u32::from(feedback),
        ],
    );
    text_caller.emit(Op::Return, &[]);
    let text_caller = Rc::new(text_caller.finish(vec![]));

    let mut interpreter = Interpreter::new();
    for _ in 0..3 {
        assert_eq!(
            interpreter
                .run(number_caller.clone())
                .expect("retorno numérico"),
            Value::from_i32(11)
        );
        let text = interpreter
            .run(text_caller.clone())
            .expect("retorno string");
        let units = string_units(interpreter.heap(), text).expect("string retornada");
        assert_eq!(
            String::from_utf16(&units).expect("UTF-16"),
            "alternating-result"
        );
    }
}

#[test]
fn jit_signature_limit_falls_back_to_generic_value_and_caches_failure() {
    let mut child_builder = BytecodeBuilder::new("jit_three_signatures");
    child_builder.param_count = 2;
    child_builder.has_env = false;
    child_builder.uses_arguments = false;
    child_builder.emit(Op::LoadArg, &[0]);
    child_builder.emit(Op::LoadArg, &[1]);
    child_builder.emit(Op::Return, &[]);
    let child = Rc::new(child_builder.finish(vec![]));

    let mut parent = BytecodeBuilder::new("jit_three_signatures_caller");
    let child_index = parent.add_function(child.clone());
    let number = parent.number_constant(7.0);
    let text = parent.string_constant("alternating");
    let feedback = parent.alloc_feedback();
    let callee = parent.alloc_reg();
    let this = parent.alloc_reg();
    let first = parent.alloc_reg();
    let second = parent.alloc_reg();
    parent.emit(Op::CreateClosure, &[child_index]);
    parent.emit(Op::StoreReg, &[u32::from(callee)]);
    parent.emit(Op::LoadUndefined, &[]);
    parent.emit(Op::StoreReg, &[u32::from(this)]);
    for (first_const, second_const) in [
        (number, number),
        (number, text),
        (text, number),
        (number, number),
        (number, number),
    ] {
        parent.emit(Op::LoadConst, &[first_const]);
        parent.emit(Op::StoreReg, &[u32::from(first)]);
        parent.emit(Op::LoadConst, &[second_const]);
        parent.emit(Op::StoreReg, &[u32::from(second)]);
        parent.emit(
            Op::Call,
            &[
                u32::from(callee),
                u32::from(this),
                u32::from(first),
                2,
                u32::from(feedback),
            ],
        );
    }
    parent.emit(Op::Return, &[]);
    let parent = Rc::new(parent.finish(vec![]));

    let mut interpreter = Interpreter::new();
    assert_eq!(
        interpreter.run(parent.clone()).expect("três assinaturas"),
        Value::from_i32(7)
    );
    let first = interpreter.jit_stats();
    assert!(
        first.compile_attempts <= 4,
        "limite de assinaturas não segurou: {first:?}"
    );
    assert_eq!(
        interpreter.run(parent).expect("repetição genérica"),
        Value::from_i32(7)
    );
    assert_eq!(
        interpreter.jit_stats().compile_attempts,
        first.compile_attempts,
        "versão genérica deveria ficar em cache"
    );

    let mut inner_builder = BytecodeBuilder::new("jit_unsupported_inner");
    inner_builder.emit(Op::LoadUndefined, &[]);
    inner_builder.emit(Op::Return, &[]);
    let inner = Rc::new(inner_builder.finish(vec![]));
    let mut failing_builder = BytecodeBuilder::new("jit_failing_compile");
    failing_builder.has_env = false;
    failing_builder.uses_arguments = false;
    let inner_index = failing_builder.add_function(inner);
    failing_builder.emit(Op::CreateClosure, &[inner_index]);
    failing_builder.emit(Op::Return, &[]);
    let failing = Rc::new(failing_builder.finish(vec![]));
    let mut closure_builder = BytecodeBuilder::new("make_failing_closure");
    let failing_index = closure_builder.add_function(failing);
    closure_builder.emit(Op::CreateClosure, &[failing_index]);
    closure_builder.emit(Op::Return, &[]);
    let failing_value = interpreter
        .run(finish(closure_builder))
        .expect("cria função com opcode não suportado");
    let global = interpreter.runtime.global_object;
    crate::object::define_own_data(
        &mut interpreter.runtime,
        global,
        &atom_objects::PropertyKey::from_utf8("jitFailingTarget"),
        failing_value,
    )
    .expect("define alvo não compilável");

    let mut failing_caller = BytecodeBuilder::new("jit_failing_caller");
    let name = failing_caller.string_constant("jitFailingTarget");
    let failing_feedback = failing_caller.alloc_feedback();
    let callee = failing_caller.alloc_reg();
    let this = failing_caller.alloc_reg();
    let arg = failing_caller.alloc_reg();
    let seven = failing_caller.number_constant(7.0);
    failing_caller.emit(Op::LoadName, &[name]);
    failing_caller.emit(Op::StoreReg, &[u32::from(callee)]);
    failing_caller.emit(Op::LoadUndefined, &[]);
    failing_caller.emit(Op::StoreReg, &[u32::from(this)]);
    failing_caller.emit(Op::LoadConst, &[seven]);
    failing_caller.emit(Op::StoreReg, &[u32::from(arg)]);
    failing_caller.emit(
        Op::Call,
        &[
            u32::from(callee),
            u32::from(this),
            u32::from(arg),
            1,
            u32::from(failing_feedback),
        ],
    );
    failing_caller.emit(Op::Return, &[]);
    let failing_caller = Rc::new(failing_caller.finish(vec![]));

    let before = interpreter.jit_stats().compile_attempts;
    assert!(interpreter.run(failing_caller.clone()).is_ok());
    let after_first = interpreter.jit_stats().compile_attempts;
    assert!(after_first > before, "compilação falha deveria ser tentada");
    assert!(interpreter.run(failing_caller).is_ok());
    assert_eq!(
        interpreter.jit_stats().compile_attempts,
        after_first,
        "falha de compilação deveria ficar em cache"
    );
}

#[test]
fn jit_argument_classification_is_unique_and_missing_is_value() {
    use atom_jit::SlotKind;

    assert_eq!(
        crate::jit::jit_arg_kind(Value::from_i32(42)),
        SlotKind::Int32
    );
    assert_eq!(crate::jit::jit_arg_kind(Value::TRUE), SlotKind::Bool);
    assert_eq!(crate::jit::jit_arg_kind(Value::FALSE), SlotKind::Bool);
    assert_eq!(crate::jit::jit_arg_kind(Value::UNDEFINED), SlotKind::Value);
    assert_eq!(crate::jit::jit_arg_kind(Value::NULL), SlotKind::Value);
    assert_eq!(
        crate::jit::jit_arg_kind(Value::from_f64(1.5)),
        SlotKind::Value
    );
}

#[test]
fn jit_missing_argument_keeps_undefined_semantics() {
    let mut interpreter = Interpreter::new();
    let mut child_builder = BytecodeBuilder::new("jit_missing_arg_target");
    child_builder.param_count = 2;
    child_builder.has_env = false;
    child_builder.uses_arguments = false;
    child_builder.emit(Op::LoadArg, &[0]);
    child_builder.emit(Op::LoadArg, &[1]);
    child_builder.emit(Op::Return, &[]);
    let child = Rc::new(child_builder.finish(vec![]));

    let mut closure_builder = BytecodeBuilder::new("create_jit_missing_arg_target");
    let child_index = closure_builder.add_function(child);
    closure_builder.emit(Op::CreateClosure, &[child_index]);
    closure_builder.emit(Op::Return, &[]);
    let target = interpreter
        .run(finish(closure_builder))
        .expect("cria alvo com dois parâmetros");
    let global = interpreter.runtime.global_object;
    crate::object::define_own_data(
        &mut interpreter.runtime,
        global,
        &atom_objects::PropertyKey::from_utf8("jitMissingArgTarget"),
        target,
    )
    .expect("define alvo global");

    let mut builder = BytecodeBuilder::new("jit_missing_arg_caller");
    let name = builder.string_constant("jitMissingArgTarget");
    let five = builder.number_constant(5.0);
    let feedback = builder.alloc_feedback();
    let callee = builder.alloc_reg();
    let this = builder.alloc_reg();
    let arg = builder.alloc_reg();
    builder.emit(Op::LoadName, &[name]);
    builder.emit(Op::StoreReg, &[u32::from(callee)]);
    builder.emit(Op::LoadUndefined, &[]);
    builder.emit(Op::StoreReg, &[u32::from(this)]);
    builder.emit(Op::LoadConst, &[five]);
    builder.emit(Op::StoreReg, &[u32::from(arg)]);
    builder.emit(
        Op::Call,
        &[
            u32::from(callee),
            u32::from(this),
            u32::from(arg),
            1,
            u32::from(feedback),
        ],
    );
    builder.emit(Op::Return, &[]);
    let caller = Rc::new(builder.finish(vec![]));

    for attempt in 0..2 {
        assert_eq!(
            interpreter
                .run(caller.clone())
                .expect("chama função com argumento faltando"),
            Value::UNDEFINED,
            "argumento ausente deveria ser undefined na chamada {attempt}"
        );
    }
    let stats = interpreter.jit_stats();
    assert!(
        stats.compiled <= 2,
        "assinatura não deve mudar entre caminhos: {stats:?}"
    );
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

#[test]
fn opt02_property_inline_caches_hit_for_get_and_set() {
    let function = atom_compiler::compile_expression(
        "(function() { const object = { value: 0 }; let sum = 0; for (let i = 0; i < 40; i++) { object.value = i; sum += object.value; } return sum; })()",
    )
    .unwrap();
    let mut interp = Interpreter::new();
    let result = interp.run(function).unwrap();

    assert_eq!(result.as_f64().unwrap(), 780.0);
    assert!(interp.ic_table().prop_hits >= 70);
    assert!(interp.ic_table().prop_misses >= 2);
}

#[test]
fn opt02_property_inline_cache_becomes_polymorphic() {
    let function = atom_compiler::compile_expression(
        "(function() { function read(object) { return object.value; } const first = { value: 1 }; const second = { other: 0, value: 2 }; return read(first) + read(second) + read(first) + read(second); })()",
    )
    .unwrap();
    let mut interp = Interpreter::new();
    let result = interp.run(function).unwrap();

    assert_eq!(result.as_f64().unwrap(), 6.0);
    assert!(
        interp
            .ic_table()
            .prop_ics()
            .any(|ic| matches!(ic, crate::PropertyIc::Polymorphic { len: 2, .. }))
    );
    assert!(interp.ic_table().prop_hits > 0);
}

#[test]
fn opt02_property_inline_cache_preserves_accessors_and_prototype_setters() {
    let function = atom_compiler::compile_expression(
        "(function() { let reads = 0; let writes = 0; const accessor = { get value() { reads++; return 7; }, set value(next) { writes += next; } }; let total = 0; for (let i = 0; i < 3; i++) { total += accessor.value; accessor.value = 2; } const prototype = { set own(next) { writes += 100; } }; const object = { own: 1 }; Object.setPrototypeOf(object, prototype); object.own = 5; return total + reads + writes + object.own; })()",
    )
    .unwrap();
    let mut interp = Interpreter::new();
    let result = interp.run(function).unwrap();

    assert_eq!(result.as_f64().unwrap(), 35.0);
}
