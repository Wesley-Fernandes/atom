//! Loop do interpretador com pilha própria e sem recursão do Rust (BC-02).

use std::rc::Rc;

use atom_bytecode::{Constant, FunctionInfo, Op, decode_instruction, verify};
use atom_gc::RootSet;
use atom_value::Value;

use crate::error::RuntimeError;
use crate::ops::{apply_binary, apply_unary, truthy};
use crate::stack::{DEFAULT_SLOT_LIMIT, DEFAULT_STACK_LIMIT, Frame, VmStack};

/// Máquina virtual de bytecode do ATOM.
///
/// O estado de execução vive em [`VmStack`]; o interpretador é dono das raízes
/// de GC que os frames compartilham. Na BC-03 o heap de strings/objetos será
/// adicionado usando o mesmo `RootSet`.
#[derive(Debug)]
pub struct Interpreter {
    stack: VmStack,
    roots: RootSet,
}

impl Interpreter {
    /// Cria um interpretador com os limites padrão de pilha.
    pub fn new() -> Self {
        Self::with_stack_limit(DEFAULT_STACK_LIMIT)
    }

    /// Cria um interpretador com limite de frames explícito.
    pub fn with_stack_limit(frame_limit: usize) -> Self {
        Self::with_roots(RootSet::new(), frame_limit)
    }

    /// Cria um interpretador compartilhando raízes com um heap existente.
    pub fn with_roots(roots: RootSet, frame_limit: usize) -> Self {
        let stack = VmStack::with_limits(roots.clone(), frame_limit, DEFAULT_SLOT_LIMIT);
        Self { stack, roots }
    }

    /// Conjunto de raízes de GC usado pelos frames.
    pub fn roots(&self) -> &RootSet {
        &self.roots
    }

    /// Pilha de execução (somente leitura).
    pub fn stack(&self) -> &VmStack {
        &self.stack
    }

    /// Pilha de execução para inspeção/controle de limites.
    pub fn stack_mut(&mut self) -> &mut VmStack {
        &mut self.stack
    }

    /// Executa uma função compilada até o frame raiz retornar.
    ///
    /// A função é verificada antes de executar. Deve ser chamada com a pilha
    /// vazia; cada frame criado durante a execução é enraizado no GC.
    ///
    /// # Errors
    ///
    /// Devolve [`RuntimeError`] para bytecode inválido, limite de pilha
    /// excedido, instrução ainda não suportada ou operando incompatível.
    pub fn run(&mut self, function: Rc<FunctionInfo>) -> Result<Value, RuntimeError> {
        if !self.stack.is_empty() {
            return Err(RuntimeError::StackNotEmpty);
        }
        match self.run_loop(function) {
            Ok(value) => Ok(value),
            Err(error) => {
                self.stack.clear();
                Err(error)
            }
        }
    }

    fn run_loop(&mut self, function: Rc<FunctionInfo>) -> Result<Value, RuntimeError> {
        verify(&function).map_err(RuntimeError::InvalidBytecode)?;
        self.stack.push(function, None)?;
        loop {
            if self.stack.is_empty() {
                return Err(RuntimeError::MissingFrame);
            }
            let next = {
                let frame = self.frame()?;
                let pc = frame.pc();
                let code = &frame.function().code;
                if pc >= code.len() {
                    None
                } else {
                    let (op, args, len) = decode_instruction(code, pc).ok_or_else(|| {
                        RuntimeError::InvalidBytecode(format!("opcode inválido em pc {pc}"))
                    })?;
                    Some((pc, op, args, len))
                }
            };
            let Some((pc, op, args, len)) = next else {
                if let Some(result) = self.finish_frame(Value::UNDEFINED) {
                    return Ok(result);
                }
                continue;
            };
            self.frame_mut()?.set_pc(pc + len);
            if let Some(result) = self.execute(pc, op, &args)? {
                return Ok(result);
            }
        }
    }

    fn execute(
        &mut self,
        pc: usize,
        op: Op,
        args: &[u32; 5],
    ) -> Result<Option<Value>, RuntimeError> {
        match op {
            Op::LoadUndefined => self.set_acc(Value::UNDEFINED)?,
            Op::LoadNull => self.set_acc(Value::NULL)?,
            Op::LoadTrue => self.set_acc(Value::TRUE)?,
            Op::LoadFalse => self.set_acc(Value::FALSE)?,
            Op::LoadConst => {
                let index = args[0];
                let value = {
                    let frame = self.frame()?;
                    match frame.function().constants.get(index as usize) {
                        Some(Constant::Number(number)) => Value::from_f64(*number),
                        Some(Constant::String(_)) => {
                            return Err(RuntimeError::UnsupportedConstant { pc, index });
                        }
                        None => return Err(RuntimeError::InvalidConstant { pc, index }),
                    }
                };
                self.set_acc(value)?;
            }
            Op::LoadReg => {
                let value = self.read_register(pc, args[0])?;
                self.set_acc(value)?;
            }
            Op::StoreReg => {
                let value = self.acc()?;
                let register = args[0] as u16;
                if !self.frame()?.set_register(register, value) {
                    return Err(RuntimeError::InvalidRegister { pc, register });
                }
            }
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Mod
            | Op::Pow
            | Op::BitOr
            | Op::BitXor
            | Op::BitAnd
            | Op::Shl
            | Op::Shr
            | Op::Ushr
            | Op::Eq
            | Op::Ne
            | Op::StrictEq
            | Op::StrictNe
            | Op::Lt
            | Op::Le
            | Op::Gt
            | Op::Ge => {
                self.binary_op(pc, op, args[0])?;
            }
            Op::Neg
            | Op::Pos
            | Op::Not
            | Op::BitNot
            | Op::Void
            | Op::Inc
            | Op::Dec
            | Op::ToNumber => {
                let value = self.acc()?;
                let result = apply_unary(op, value).ok_or(RuntimeError::NotNumeric { pc, op })?;
                self.set_acc(result)?;
            }
            Op::Jump => self.jump(pc, args[0])?,
            Op::JumpIfFalse => {
                if !truthy(self.acc()?) {
                    self.jump(pc, args[0])?;
                }
            }
            Op::JumpIfTrue => {
                if truthy(self.acc()?) {
                    self.jump(pc, args[0])?;
                }
            }
            Op::JumpIfNullish => {
                let value = self.acc()?;
                if value.is_null() || value.is_undefined() {
                    self.jump(pc, args[0])?;
                }
            }
            Op::JumpIfNotUndefined => {
                if !self.acc()?.is_undefined() {
                    self.jump(pc, args[0])?;
                }
            }
            Op::Return => {
                let value = self.acc()?;
                return Ok(self.finish_frame(value));
            }
            other => {
                return Err(RuntimeError::UnsupportedInstruction { pc, op: other });
            }
        }
        Ok(None)
    }

    fn finish_frame(&mut self, value: Value) -> Option<Value> {
        let popped = self.stack.pop()?;
        if let Some(caller) = self.stack.top_mut() {
            caller.set_accumulator(value);
            drop(popped);
            None
        } else {
            drop(popped);
            Some(value)
        }
    }

    fn frame(&self) -> Result<&Frame, RuntimeError> {
        self.stack.top().ok_or(RuntimeError::MissingFrame)
    }

    fn frame_mut(&mut self) -> Result<&mut Frame, RuntimeError> {
        self.stack.top_mut().ok_or(RuntimeError::MissingFrame)
    }

    fn acc(&self) -> Result<Value, RuntimeError> {
        Ok(self.frame()?.accumulator())
    }

    fn set_acc(&self, value: Value) -> Result<(), RuntimeError> {
        self.frame()?.set_accumulator(value);
        Ok(())
    }

    fn read_register(&self, pc: usize, raw: u32) -> Result<Value, RuntimeError> {
        let register = raw as u16;
        self.frame()?
            .register(register)
            .ok_or(RuntimeError::InvalidRegister { pc, register })
    }

    fn binary_op(&self, pc: usize, op: Op, raw: u32) -> Result<(), RuntimeError> {
        let register = raw as u16;
        let frame = self.frame()?;
        let left = frame
            .register(register)
            .ok_or(RuntimeError::InvalidRegister { pc, register })?;
        let right = frame.accumulator();
        let result = apply_binary(op, left, right).ok_or(RuntimeError::NotNumeric { pc, op })?;
        frame.set_accumulator(result);
        Ok(())
    }

    fn jump(&mut self, pc: usize, target: u32) -> Result<(), RuntimeError> {
        let target = target as usize;
        let frame = self.frame_mut()?;
        if target > frame.function().code.len() {
            return Err(RuntimeError::InvalidBytecode(format!(
                "salto para {target} fora do código em pc {pc}"
            )));
        }
        frame.set_pc(target);
        Ok(())
    }
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}
