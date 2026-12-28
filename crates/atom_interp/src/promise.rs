//! Promises, `async/await` e fila de microtasks (BC-10).

use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_gc::RootGuard;
use atom_value::Value;

use crate::RuntimeError;
use crate::builtins::{self, ErrorKind, NativeId};
use crate::generator::{ResumeKind, make_iter_result};
use crate::interp::Interpreter;
use crate::object::{
    self, alloc_array_value, alloc_object_value, alloc_object_with_proto, hidden_get, hidden_set,
    is_object_like,
};
use crate::vm_ops::get_property_value;

/// Tarefa da fila de microtasks.
pub(crate) enum Microtask {
    Reaction {
        reaction: Value,
        fulfilled: bool,
        value: Value,
        _reaction_guard: RootGuard,
        _value_guard: RootGuard,
    },
    Callback {
        job: Value,
        args: Vec<Value>,
        _guards: Vec<RootGuard>,
    },
}

fn key(name: &str) -> atom_objects::PropertyKey {
    atom_objects::PropertyKey::from_utf8(name)
}

/// Aloca uma promise pendente.
pub(crate) fn alloc_promise(rt: &mut crate::runtime::Runtime) -> Result<Value, RuntimeError> {
    let proto = rt.intrinsics.promise_proto;
    let promise = alloc_object_with_proto(rt, proto)?;
    let guard = rt.roots.pin(promise);
    hidden_set(rt, promise, "promise", Value::from_i32(0))?;
    hidden_set(rt, promise, "promise_value", Value::UNDEFINED)?;
    let reactions = alloc_array_value(rt)?;
    let reactions_guard = rt.roots.pin(reactions);
    hidden_set(rt, promise, "promise_reactions", reactions)?;
    drop(reactions_guard);
    drop(guard);
    Ok(promise)
}

/// Estado numérico da promise: 0 pendente, 1 cumprida, 2 rejeitada.
pub(crate) fn promise_state(rt: &crate::runtime::Runtime, promise: Value) -> Option<i32> {
    if !is_promise(rt, promise) {
        return None;
    }
    hidden_get(rt, promise, "promise").and_then(|value| value.as_int32())
}

pub(crate) fn is_promise(rt: &crate::runtime::Runtime, value: Value) -> bool {
    hidden_get(rt, value, "promise").is_some()
}

fn enqueue_reaction(
    rt: &mut crate::runtime::Runtime,
    reaction: Value,
    fulfilled: bool,
    value: Value,
) {
    let reaction_guard = rt.roots.pin(reaction);
    let value_guard = rt.roots.pin(value);
    rt.microtasks.push_back(Microtask::Reaction {
        reaction,
        fulfilled,
        value,
        _reaction_guard: reaction_guard,
        _value_guard: value_guard,
    });
}

pub(crate) fn settle_promise(
    interp: &mut Interpreter,
    promise: Value,
    fulfilled: bool,
    value: Value,
) -> Result<(), RuntimeError> {
    let rt = &mut interp.runtime;
    if promise_state(rt, promise) != Some(0) {
        return Ok(());
    }
    hidden_set(
        rt,
        promise,
        "promise",
        Value::from_i32(if fulfilled { 1 } else { 2 }),
    )?;
    hidden_set(rt, promise, "promise_value", value)?;
    let reactions = hidden_get(rt, promise, "promise_reactions").unwrap_or(Value::UNDEFINED);
    if rt.is_array(reactions) {
        let length = atom_objects::array_length(&rt.heap, reactions).unwrap_or(0);
        for index in 0..length {
            if let Some(reaction) = atom_objects::array_get(&rt.heap, reactions, index) {
                enqueue_reaction(rt, reaction, fulfilled, value);
            }
        }
    }
    Ok(())
}

pub(crate) fn reject_promise(
    interp: &mut Interpreter,
    promise: Value,
    reason: Value,
) -> Result<(), RuntimeError> {
    settle_promise(interp, promise, false, reason)
}

pub(crate) fn resolve_promise(
    interp: &mut Interpreter,
    promise: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    if promise_state(&interp.runtime, promise) != Some(0) {
        return Ok(());
    }
    if value == promise {
        let rt = &mut interp.runtime;
        let error = builtins::new_error(rt, ErrorKind::TypeError, "promise resolve ciclo")?;
        return reject_promise(interp, promise, error);
    }
    if is_promise(&interp.runtime, value) {
        promise_then_internal(interp, value, Value::UNDEFINED, Value::UNDEFINED, promise)?;
        return Ok(());
    }
    if is_object_like(&interp.runtime, value) || interp.runtime.is_function(value) {
        let then = get_property_value(interp, value, &key("then"))?;
        if object::is_callable(&interp.runtime, then) {
            let resolve_fn = make_promise_resolver(interp, promise, NativeId::PromiseResolveFn)?;
            let reject_fn = make_promise_resolver(interp, promise, NativeId::PromiseRejectFn)?;
            let guards = [
                interp.runtime.roots.pin(then),
                interp.runtime.roots.pin(resolve_fn),
                interp.runtime.roots.pin(reject_fn),
                interp.runtime.roots.pin(value),
            ];
            let result = interp.invoke_callable(then, value, &[resolve_fn, reject_fn], false);
            drop(guards);
            match result {
                Err(RuntimeError::Thrown(reason)) => reject_promise(interp, promise, reason)?,
                Err(other) => return Err(other),
                _ => {}
            }
            return Ok(());
        }
    }
    settle_promise(interp, promise, true, value)
}

fn make_promise_resolver(
    interp: &mut Interpreter,
    promise: Value,
    id: NativeId,
) -> Result<Value, RuntimeError> {
    let name = if id == NativeId::PromiseResolveFn {
        "resolve"
    } else {
        "reject"
    };
    let function = builtins::create_native_function(&mut interp.runtime, id, name, 1, false)?;
    let guard = interp.runtime.roots.pin(function);
    hidden_set(&mut interp.runtime, function, "promise_target", promise)?;
    drop(guard);
    Ok(function)
}

/// Anexa reações a uma promise; se `existing_child` for `Some`, usa-a como filha.
pub(crate) fn promise_then_internal(
    interp: &mut Interpreter,
    promise: Value,
    on_fulfilled: Value,
    on_rejected: Value,
    existing_child: Value,
) -> Result<Value, RuntimeError> {
    if !is_promise(&interp.runtime, promise) {
        return Err(RuntimeError::TypeError(
            "método requires uma Promise".to_string(),
        ));
    }
    let promise_guard = interp.runtime.roots.pin(promise);
    let child = if existing_child.is_undefined() {
        alloc_promise(&mut interp.runtime)?
    } else {
        existing_child
    };
    let child_guard = interp.runtime.roots.pin(child);
    let on_fulfilled_guard = interp.runtime.roots.pin(on_fulfilled);
    let on_rejected_guard = interp.runtime.roots.pin(on_rejected);
    let rt = &mut interp.runtime;
    let reaction = alloc_object_value(rt)?;
    let reaction_guard = rt.roots.pin(reaction);
    let guards = [
        child_guard,
        reaction_guard,
        on_fulfilled_guard,
        on_rejected_guard,
    ];
    hidden_set(rt, reaction, "reaction_on_fulfilled", on_fulfilled)?;
    hidden_set(rt, reaction, "reaction_on_rejected", on_rejected)?;
    hidden_set(rt, reaction, "reaction_child", child)?;
    let state = promise_state(rt, promise).unwrap_or(0);
    let value = hidden_get(rt, promise, "promise_value").unwrap_or(Value::UNDEFINED);
    if state == 0 {
        let reactions = hidden_get(rt, promise, "promise_reactions").unwrap_or(Value::UNDEFINED);
        if rt.is_array(reactions) {
            let length = atom_objects::array_length(&rt.heap, reactions).unwrap_or(0);
            atom_objects::array_set(&mut rt.heap, reactions, length, reaction)?;
        }
    } else {
        enqueue_reaction(rt, reaction, state == 1, value);
    }
    drop(guards);
    drop(promise_guard);
    Ok(child)
}

pub(crate) fn promise_then(
    interp: &mut Interpreter,
    promise: Value,
    on_fulfilled: Value,
    on_rejected: Value,
) -> Result<Value, RuntimeError> {
    promise_then_internal(interp, promise, on_fulfilled, on_rejected, Value::UNDEFINED)
}

/// Converte um valor em promise (retorna a própria promise se já for uma).
pub(crate) fn to_promise(interp: &mut Interpreter, value: Value) -> Result<Value, RuntimeError> {
    if is_promise(&interp.runtime, value) {
        return Ok(value);
    }
    let promise = alloc_promise(&mut interp.runtime)?;
    let guard = interp.runtime.roots.pin(promise);
    resolve_promise(interp, promise, value)?;
    drop(guard);
    Ok(promise)
}

fn engine_error_value(
    interp: &mut Interpreter,
    error: RuntimeError,
) -> Result<Result<Value, RuntimeError>, RuntimeError> {
    let value = match error {
        RuntimeError::Thrown(value) => value,
        RuntimeError::TypeError(message) => {
            builtins::new_error(&mut interp.runtime, ErrorKind::TypeError, &message)?
        }
        RuntimeError::ReferenceError(message) => {
            builtins::new_error(&mut interp.runtime, ErrorKind::ReferenceError, &message)?
        }
        RuntimeError::RangeError(message) => {
            builtins::new_error(&mut interp.runtime, ErrorKind::RangeError, &message)?
        }
        RuntimeError::SyntaxError(message) => {
            builtins::new_error(&mut interp.runtime, ErrorKind::SyntaxError, &message)?
        }
        other => return Err(other),
    };
    Ok(Ok(value))
}

fn run_reaction(
    interp: &mut Interpreter,
    reaction: Value,
    fulfilled: bool,
    value: Value,
) -> Result<(), RuntimeError> {
    let handler_key = if fulfilled {
        "reaction_on_fulfilled"
    } else {
        "reaction_on_rejected"
    };
    let handler = hidden_get(&interp.runtime, reaction, handler_key).unwrap_or(Value::UNDEFINED);
    let child = hidden_get(&interp.runtime, reaction, "reaction_child")
        .ok_or_else(|| RuntimeError::TypeError("reação inválida".to_string()))?;
    if !object::is_callable(&interp.runtime, handler) {
        return if fulfilled {
            resolve_promise(interp, child, value)
        } else {
            reject_promise(interp, child, value)
        };
    }
    let guards = [
        interp.runtime.roots.pin(handler),
        interp.runtime.roots.pin(value),
        interp.runtime.roots.pin(child),
    ];
    let outcome = interp.invoke_callable(handler, Value::UNDEFINED, &[value], false);
    drop(guards);
    match outcome {
        Ok(result) => resolve_promise(interp, child, result),
        Err(error) => {
            let converted = engine_error_value(interp, error)?;
            match converted {
                Ok(reason) => reject_promise(interp, child, reason),
                Err(other) => Err(other),
            }
        }
    }
}

impl Interpreter {
    /// Executa as microtasks pendentes na ordem FIFO.
    pub fn drain_microtasks(&mut self) -> Result<(), RuntimeError> {
        let mut guard = 0usize;
        while let Some(task) = self.runtime.microtasks.pop_front() {
            guard += 1;
            if guard > 10_000_000 {
                return Err(RuntimeError::RangeError(
                    "loop infinito de microtasks".to_string(),
                ));
            }
            match task {
                Microtask::Reaction {
                    reaction,
                    fulfilled,
                    value,
                    _reaction_guard,
                    _value_guard,
                } => {
                    let result = run_reaction(self, reaction, fulfilled, value);
                    drop(_reaction_guard);
                    drop(_value_guard);
                    result?;
                }
                Microtask::Callback {
                    job,
                    args,
                    _guards: _,
                } => {
                    self.invoke_callable(job, Value::UNDEFINED, &args, false)?;
                }
            }
        }
        Ok(())
    }

    /// Inicia uma função `async`, executando até o primeiro `await`.
    pub(crate) fn start_async_function(
        &mut self,
        function: Value,
        info: Rc<FunctionInfo>,
        this: Value,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let guards: Vec<_> = args
            .iter()
            .map(|value| self.runtime.roots.pin(*value))
            .collect();
        let function_guard = self.runtime.roots.pin(function);
        let this_guard = self.runtime.roots.pin(this);
        let generator = self.create_generator(function, info, this, args)?;
        let generator_guard = self.runtime.roots.pin(generator);
        let promise = alloc_promise(&mut self.runtime)?;
        let promise_guard = self.runtime.roots.pin(promise);
        hidden_set(&mut self.runtime, generator, "async_promise", promise)?;
        self.continue_async(generator, ResumeKind::Next, Value::UNDEFINED)?;
        drop(promise_guard);
        drop(generator_guard);
        drop(this_guard);
        drop(function_guard);
        drop(guards);
        Ok(promise)
    }

    fn make_async_resume(
        &mut self,
        generator: Value,
        kind: ResumeKind,
    ) -> Result<Value, RuntimeError> {
        let name = if kind == ResumeKind::Throw {
            "async_reject"
        } else {
            "async_resume"
        };
        let function = builtins::create_native_function(
            &mut self.runtime,
            NativeId::AsyncResumeFn,
            name,
            1,
            false,
        )?;
        let guard = self.runtime.roots.pin(function);
        hidden_set(&mut self.runtime, function, "async_gen", generator)?;
        hidden_set(
            &mut self.runtime,
            function,
            "async_kind",
            Value::from_i32(if kind == ResumeKind::Throw { 2 } else { 1 }),
        )?;
        drop(guard);
        Ok(function)
    }

    /// Continua a execução de uma função `async` após `yield`/`await` ou conclusão.
    pub(crate) fn continue_async(
        &mut self,
        generator: Value,
        kind: ResumeKind,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let generator_guard = self.runtime.roots.pin(generator);
        let value_guard = self.runtime.roots.pin(value);
        let promise =
            hidden_get(&self.runtime, generator, "async_promise").unwrap_or(Value::UNDEFINED);
        let promise_guard = self.runtime.roots.pin(promise);
        let outcome = self.resume_generator(generator, kind, value);
        match outcome {
            Err(error) => {
                let converted = engine_error_value(self, error)?;
                match converted {
                    Ok(reason) => {
                        let reason_guard = self.runtime.roots.pin(reason);
                        reject_promise(self, promise, reason)?;
                        drop(reason_guard);
                        Ok(())
                    }
                    Err(other) => Err(other),
                }
            }
            Ok(result_object) => {
                let result_guard = self.runtime.roots.pin(result_object);
                let done_value = get_property_value(self, result_object, &key("done"))?;
                let done = self.runtime.coerce_boolean(done_value);
                let yielded = get_property_value(self, result_object, &key("value"))?;
                let yielded_guard = self.runtime.roots.pin(yielded);
                drop(result_guard);
                if done {
                    let result = resolve_promise(self, promise, yielded);
                    drop(yielded_guard);
                    drop(promise_guard);
                    drop(value_guard);
                    drop(generator_guard);
                    return result;
                }
                let awaited = to_promise(self, yielded)?;
                let awaited_guard = self.runtime.roots.pin(awaited);
                let on_fulfilled = self.make_async_resume(generator, ResumeKind::Next)?;
                let on_fulfilled_guard = self.runtime.roots.pin(on_fulfilled);
                let on_rejected = self.make_async_resume(generator, ResumeKind::Throw)?;
                let on_rejected_guard = self.runtime.roots.pin(on_rejected);
                let result = promise_then(self, awaited, on_fulfilled, on_rejected);
                drop(on_rejected_guard);
                drop(on_fulfilled_guard);
                drop(awaited_guard);
                drop(yielded_guard);
                drop(promise_guard);
                drop(value_guard);
                drop(generator_guard);
                result?;
                Ok(())
            }
        }
    }
}

/// Implementa `Promise.prototype.then/catch` e `AsyncResumeFn`.
pub(crate) fn promise_method(
    interp: &mut Interpreter,
    id: NativeId,
    this: Value,
    args: &[Value],
    callee: Value,
) -> Result<Value, RuntimeError> {
    match id {
        NativeId::PromiseResolveFn => {
            let target =
                hidden_get(&interp.runtime, callee, "promise_target").unwrap_or(Value::UNDEFINED);
            let value = args.first().copied().unwrap_or(Value::UNDEFINED);
            resolve_promise(interp, target, value)?;
            Ok(Value::UNDEFINED)
        }
        NativeId::PromiseRejectFn => {
            let target =
                hidden_get(&interp.runtime, callee, "promise_target").unwrap_or(Value::UNDEFINED);
            let value = args.first().copied().unwrap_or(Value::UNDEFINED);
            reject_promise(interp, target, value)?;
            Ok(Value::UNDEFINED)
        }
        NativeId::AsyncResumeFn => {
            let generator =
                hidden_get(&interp.runtime, callee, "async_gen").unwrap_or(Value::UNDEFINED);
            let kind = hidden_get(&interp.runtime, callee, "async_kind")
                .and_then(|value| value.as_int32())
                .unwrap_or(1);
            let value = args.first().copied().unwrap_or(Value::UNDEFINED);
            let resume = if kind == 2 {
                ResumeKind::Throw
            } else {
                ResumeKind::Next
            };
            interp.continue_async(generator, resume, value)?;
            Ok(Value::UNDEFINED)
        }
        NativeId::PromiseThen => {
            let on_fulfilled = args.first().copied().unwrap_or(Value::UNDEFINED);
            let on_rejected = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            promise_then(interp, this, on_fulfilled, on_rejected)
        }
        NativeId::PromiseCatch => {
            let on_rejected = args.first().copied().unwrap_or(Value::UNDEFINED);
            promise_then(interp, this, Value::UNDEFINED, on_rejected)
        }
        NativeId::PromiseResolve => {
            let value = args.first().copied().unwrap_or(Value::UNDEFINED);
            to_promise(interp, value)
        }
        NativeId::PromiseReject => {
            let reason = args.first().copied().unwrap_or(Value::UNDEFINED);
            let promise = alloc_promise(&mut interp.runtime)?;
            let guard = interp.runtime.roots.pin(promise);
            reject_promise(interp, promise, reason)?;
            drop(guard);
            Ok(promise)
        }
        NativeId::PromiseRace => {
            promise_race(interp, args.first().copied().unwrap_or(Value::UNDEFINED))
        }
        NativeId::PromiseCtor => {
            let executor = args.first().copied().unwrap_or(Value::UNDEFINED);
            if !object::is_callable(&interp.runtime, executor) {
                return Err(RuntimeError::TypeError(
                    "Promise exige um executor".to_string(),
                ));
            }
            let promise = alloc_promise(&mut interp.runtime)?;
            let guard = interp.runtime.roots.pin(promise);
            let resolve_fn = make_promise_resolver(interp, promise, NativeId::PromiseResolveFn)?;
            let reject_fn = make_promise_resolver(interp, promise, NativeId::PromiseRejectFn)?;
            let guards = [
                interp.runtime.roots.pin(resolve_fn),
                interp.runtime.roots.pin(reject_fn),
                interp.runtime.roots.pin(executor),
            ];
            let outcome =
                interp.invoke_callable(executor, Value::UNDEFINED, &[resolve_fn, reject_fn], false);
            drop(guards);
            match outcome {
                Ok(_) => {}
                Err(error) => {
                    let converted = engine_error_value(interp, error)?;
                    match converted {
                        Ok(reason) => reject_promise(interp, promise, reason)?,
                        Err(other) => {
                            drop(guard);
                            return Err(other);
                        }
                    }
                }
            }
            drop(guard);
            Ok(promise)
        }
        _ => Err(RuntimeError::TypeError(
            "método de promise desconhecido".to_string(),
        )),
    }
}

fn attach_race_value(
    interp: &mut Interpreter,
    value: Value,
    on_fulfilled: Value,
    on_rejected: Value,
) -> Result<(), RuntimeError> {
    let promise = to_promise(interp, value)?;
    let promise_guard = interp.runtime.roots.pin(promise);
    let on_fulfilled_guard = interp.runtime.roots.pin(on_fulfilled);
    let on_rejected_guard = interp.runtime.roots.pin(on_rejected);
    let child = promise_then(interp, promise, on_fulfilled, on_rejected)?;
    let child_guard = interp.runtime.roots.pin(child);
    drop(child_guard);
    drop(on_rejected_guard);
    drop(on_fulfilled_guard);
    drop(promise_guard);
    Ok(())
}

fn promise_race(interp: &mut Interpreter, iterable: Value) -> Result<Value, RuntimeError> {
    let race = alloc_promise(&mut interp.runtime)?;
    let race_guard = interp.runtime.roots.pin(race);
    let on_fulfilled = make_promise_resolver(interp, race, NativeId::PromiseResolveFn)?;
    let on_fulfilled_guard = interp.runtime.roots.pin(on_fulfilled);
    let on_rejected = make_promise_resolver(interp, race, NativeId::PromiseRejectFn)?;
    let on_rejected_guard = interp.runtime.roots.pin(on_rejected);
    let iterable_guard = interp.runtime.roots.pin(iterable);

    let iterator_method = get_property_value(interp, iterable, &key("Symbol(Symbol.iterator)"))?;
    if object::is_callable(&interp.runtime, iterator_method) {
        let iterator_method_guard = interp.runtime.roots.pin(iterator_method);
        let iterator = interp.invoke_callable(iterator_method, iterable, &[], false)?;
        let iterator_guard = interp.runtime.roots.pin(iterator);
        if !is_object_like(&interp.runtime, iterator) && !interp.runtime.is_function(iterator) {
            return Err(RuntimeError::TypeError(
                "Iterator is not an object".to_string(),
            ));
        }
        loop {
            let next_method = get_property_value(interp, iterator, &key("next"))?;
            if !object::is_callable(&interp.runtime, next_method) {
                return Err(RuntimeError::TypeError(
                    "Iterator next is not a function".to_string(),
                ));
            }
            let next_method_guard = interp.runtime.roots.pin(next_method);
            let step = interp.invoke_callable(next_method, iterator, &[], false)?;
            let step_guard = interp.runtime.roots.pin(step);
            if !is_object_like(&interp.runtime, step) && !interp.runtime.is_function(step) {
                return Err(RuntimeError::TypeError(
                    "Iterator result is not an object".to_string(),
                ));
            }
            let done = get_property_value(interp, step, &key("done"))?;
            if interp.runtime.coerce_boolean(done) {
                drop(step_guard);
                drop(next_method_guard);
                break;
            }
            let value = get_property_value(interp, step, &key("value"))?;
            let value_guard = interp.runtime.roots.pin(value);
            attach_race_value(interp, value, on_fulfilled, on_rejected)?;
            drop(value_guard);
            drop(step_guard);
            drop(next_method_guard);
        }
        drop(iterator_guard);
        drop(iterator_method_guard);
    } else if interp.runtime.is_array(iterable) {
        let length = atom_objects::array_length(&interp.runtime.heap, iterable).unwrap_or(0);
        for index in 0..length {
            let value = atom_objects::array_get(&interp.runtime.heap, iterable, index)
                .unwrap_or(Value::UNDEFINED);
            let value_guard = interp.runtime.roots.pin(value);
            attach_race_value(interp, value, on_fulfilled, on_rejected)?;
            drop(value_guard);
        }
    } else {
        return Err(RuntimeError::TypeError(
            "Promise.race requires an iterable".to_string(),
        ));
    }

    drop(iterable_guard);
    drop(on_rejected_guard);
    drop(on_fulfilled_guard);
    drop(race_guard);
    Ok(race)
}

// Import usado apenas para o tipo de resultado de `make_iter_result` em testes futuros.
#[allow(dead_code)]
fn _result_type(interp: &mut Interpreter, value: Value) -> Result<Value, RuntimeError> {
    make_iter_result(&mut interp.runtime, value, false)
}
