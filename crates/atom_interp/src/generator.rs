//! Geradores: criação, suspensão em `yield` e retomada por `next`/`return`/`throw`.

use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::builtins::NativeId;
use crate::interp::Interpreter;
use crate::object::{
    alloc_object_value, alloc_object_with_proto, define_own_data, hidden_get, hidden_set,
};
use crate::stack::Frame;

/// Estado de um gerador suspenso ou concluído.
pub(crate) struct GeneratorState {
    pub(crate) frame: Option<Frame>,
    pub(crate) started: bool,
    pub(crate) done: bool,
    pub(crate) running: bool,
}

/// Tipo de retomada de um gerador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResumeKind {
    Next,
    Return,
    Throw,
}

/// Cria o objeto `{ value, done }` devolvido pelo protocolo de iterador.
pub(crate) fn make_iter_result(
    rt: &mut crate::runtime::Runtime,
    value: Value,
    done: bool,
) -> Result<Value, RuntimeError> {
    let value_guard = rt.roots.pin(value);
    let object = alloc_object_value(rt)?;
    let guard = rt.roots.pin(object);
    define_own_data(
        rt,
        object,
        &atom_objects::PropertyKey::from_utf8("value"),
        value,
    )?;
    define_own_data(
        rt,
        object,
        &atom_objects::PropertyKey::from_utf8("done"),
        Value::from_bool(done),
    )?;
    drop(guard);
    drop(value_guard);
    Ok(object)
}

impl Interpreter {
    /// Cria um objeto gerador suspenso no estado inicial.
    pub(crate) fn create_generator(
        &mut self,
        function: Value,
        info: Rc<FunctionInfo>,
        this: Value,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let proto = self.runtime.intrinsics.generator_proto;
        let object = alloc_object_with_proto(&mut self.runtime, proto)?;
        let guard = self.runtime.roots.pin(object);
        hidden_set(&mut self.runtime, object, "gen", Value::TRUE)?;
        self.push_js_call(function, info, this, args, false, Value::UNDEFINED, None)?;
        let mut frame = self.stack.pop().ok_or(RuntimeError::MissingFrame)?;
        frame.set_generator(object);
        frame.nested_root = true;
        let cell = object
            .as_cell()
            .ok_or_else(|| RuntimeError::TypeError("gerador inválido".to_string()))?;
        self.runtime.generators.insert(
            cell,
            GeneratorState {
                frame: Some(frame),
                started: false,
                done: false,
                running: false,
            },
        );
        drop(guard);
        Ok(object)
    }

    fn mark_generator_done(&mut self, cell: CellId) {
        if let Some(state) = self.runtime.generators.get_mut(&cell) {
            state.frame = None;
            state.done = true;
            state.running = false;
        }
    }

    /// Retoma um gerador com `next`, `return` ou `throw`.
    pub(crate) fn resume_generator(
        &mut self,
        generator: Value,
        kind: ResumeKind,
        argument: Value,
    ) -> Result<Value, RuntimeError> {
        let Some(cell) = generator.as_cell() else {
            return Err(RuntimeError::TypeError(
                "valor não é um gerador".to_string(),
            ));
        };
        if hidden_get(&self.runtime, generator, "gen") != Some(Value::TRUE) {
            return Err(RuntimeError::TypeError(
                "valor não é um gerador".to_string(),
            ));
        }
        let (done, started, running, has_frame) = match self.runtime.generators.get(&cell) {
            Some(state) => (
                state.done,
                state.started,
                state.running,
                state.frame.is_some(),
            ),
            None => return Err(RuntimeError::TypeError("gerador inválido".to_string())),
        };
        if running {
            return Err(RuntimeError::TypeError(
                "generator is already running".to_string(),
            ));
        }
        if done || !has_frame {
            self.mark_generator_done(cell);
            if kind == ResumeKind::Throw {
                return Err(RuntimeError::Thrown(argument));
            }
            let value = if kind == ResumeKind::Return {
                argument
            } else {
                Value::UNDEFINED
            };
            return make_iter_result(&mut self.runtime, value, true);
        }
        if !started && kind == ResumeKind::Return {
            self.mark_generator_done(cell);
            return make_iter_result(&mut self.runtime, argument, true);
        }
        if !started && kind == ResumeKind::Throw {
            self.mark_generator_done(cell);
            return Err(RuntimeError::Thrown(argument));
        }
        if started && kind == ResumeKind::Return {
            self.mark_generator_done(cell);
            return make_iter_result(&mut self.runtime, argument, true);
        }
        let mut frame = {
            let Some(state) = self.runtime.generators.get_mut(&cell) else {
                return Err(RuntimeError::TypeError("gerador inválido".to_string()));
            };
            state.started = true;
            state.running = true;
            let Some(frame) = state.frame.take() else {
                return Err(RuntimeError::TypeError("gerador inválido".to_string()));
            };
            frame
        };
        frame.set_generator(generator);
        frame.nested_root = true;
        if kind == ResumeKind::Next {
            frame.set_accumulator(argument);
        }
        self.stack.push_frame(frame)?;
        if self.native_depth >= 64 {
            self.stack.pop();
            self.mark_generator_done(cell);
            return Err(RuntimeError::RangeError(
                "limite de aninhamento de geradores excedido".to_string(),
            ));
        }
        self.native_depth += 1;
        let outcome = if kind == ResumeKind::Throw {
            self.dispatch_throw_for_generator(argument)
        } else {
            Ok(None)
        };
        let result = match outcome {
            Ok(Some(value)) => Ok(value),
            Ok(None) => self.run_until_nested_root(),
            Err(error) => Err(error),
        };
        self.native_depth -= 1;
        match result {
            Ok(value) => {
                if let Some(state) = self.runtime.generators.get(&cell)
                    && !state.done
                {
                    if let Some(state) = self.runtime.generators.get_mut(&cell) {
                        state.running = false;
                    }
                }
                Ok(value)
            }
            Err(error) => {
                if matches!(error, RuntimeError::Thrown(_)) {
                    self.mark_generator_done(cell);
                } else {
                    if let Some(state) = self.runtime.generators.get_mut(&cell) {
                        state.running = false;
                    }
                }
                Err(error)
            }
        }
    }
}

/// Despacha `generator.next/return/throw`.
pub(crate) fn generator_method(
    interp: &mut Interpreter,
    id: NativeId,
    this: Value,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let kind = match id {
        NativeId::GeneratorNext => ResumeKind::Next,
        NativeId::GeneratorReturn => ResumeKind::Return,
        NativeId::GeneratorThrow => ResumeKind::Throw,
        _ => {
            return Err(RuntimeError::TypeError(
                "método de gerador desconhecido".to_string(),
            ));
        }
    };
    let argument = args.first().copied().unwrap_or(Value::UNDEFINED);
    interp.resume_generator(this, kind, argument)
}
