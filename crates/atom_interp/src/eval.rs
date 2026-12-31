//! `eval` e construtor `Function` (BC-12).

use crate::RuntimeError;
use crate::builtins::NativeId;
use crate::interp::Interpreter;
use crate::stack::FrameState;
use atom_value::Value;

fn to_text(interp: &mut Interpreter, value: Value) -> Result<String, RuntimeError> {
    let string = interp.runtime_mut().coerce_string(value)?;
    interp
        .runtime_mut()
        .string_text(string)
        .ok_or_else(|| RuntimeError::TypeError("valor não é string".to_string()))
}

/// Chama `eval(source)` no escopo do chamador.
pub(crate) fn eval_call(interp: &mut Interpreter, args: &[Value]) -> Result<Value, RuntimeError> {
    let source = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !interp.runtime.is_string(source) {
        return Ok(source);
    }
    let text = interp
        .runtime_mut()
        .string_text(source)
        .ok_or_else(|| RuntimeError::TypeError("valor não é string".to_string()))?;
    let (strict, env, this, new_target) = {
        let frame = interp.stack.top().ok_or(RuntimeError::MissingFrame)?;
        (
            frame.function().strict,
            frame
                .env()
                .map(Value::from_cell)
                .unwrap_or(Value::UNDEFINED),
            frame.this(),
            frame.new_target(),
        )
    };
    let info = atom_compiler::compile_eval(&text, strict)
        .map_err(|error| RuntimeError::SyntaxError(error.to_string()))?;
    let state = FrameState {
        env,
        callee: Value::UNDEFINED,
        this,
        new_target,
        arguments: Value::UNDEFINED,
        is_construct: false,
    };
    if interp.native_depth >= 64 {
        return Err(RuntimeError::RangeError(
            "limite de aninhamento de eval excedido".to_string(),
        ));
    }
    interp.runtime.bump_global_version();
    interp.stack.push_call(info, None, state, true, &[])?;
    interp.native_depth += 1;
    interp.runtime.eval_depth += 1;
    let result = interp.run_until_nested_root();
    interp.runtime.eval_depth -= 1;
    interp.native_depth -= 1;
    interp.runtime.bump_global_version();
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            interp.stack.clear();
            Err(error)
        }
    }
}

/// Implementa `new Function(p1, p2, body)`.
pub(crate) fn function_constructor(
    interp: &mut Interpreter,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let mut params = Vec::new();
    let body = if args.is_empty() {
        String::new()
    } else {
        for value in &args[..args.len() - 1] {
            params.push(to_text(interp, *value)?);
        }
        to_text(interp, args[args.len() - 1])?
    };
    let info = atom_compiler::compile_function_source(&params, &body)
        .map_err(|error| RuntimeError::SyntaxError(error.to_string()))?;
    let global_env = interp
        .runtime
        .global_env
        .map(Value::from_cell)
        .unwrap_or(Value::UNDEFINED);
    interp.create_closure_in(
        info,
        global_env,
        Value::UNDEFINED,
        Value::UNDEFINED,
        Value::UNDEFINED,
    )
}

/// Despacha identificadores nativos de `eval`/`Function`.
#[allow(dead_code)]
pub(crate) fn native_id(id: NativeId) -> bool {
    matches!(id, NativeId::Eval | NativeId::FunctionCtor)
}
