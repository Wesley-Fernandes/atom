//! Pilha lógica de execução: frames explícitos, slots enraizados no GC e
//! limite de profundidade (ADR 0004).
//!
//! Nenhum frame usa a pilha nativa do Rust; chamadas JavaScript futuras
//! empilham novos frames nesta mesma estrutura e o loop do interpretador
//! continua iterativo.

use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_gc::{RootSet, SlotArray};
use atom_value::{CellId, Value};

use crate::RuntimeError;

/// Limite padrão de frames empilhados.
pub const DEFAULT_STACK_LIMIT: usize = 1024;
/// Limite padrão de slots vivos somando todos os frames (~8 MiB).
pub const DEFAULT_SLOT_LIMIT: usize = 1 << 20;
/// Índice do acumulador dentro dos slots do frame.
pub const ACCUMULATOR_SLOT: usize = 0;

/// Slots internos do frame (env, função, `this`, `new.target`, `arguments`,
/// valor pendente, objeto gerador e reserva). Eles são raízes de GC, mas não
/// contam como registradores do bytecode.
pub(crate) const INTERNAL_SLOTS: usize = 8;
pub(crate) const INTERNAL_ENV: usize = 0;
pub(crate) const INTERNAL_CALLEE: usize = 1;
pub(crate) const INTERNAL_THIS: usize = 2;
pub(crate) const INTERNAL_NEW_TARGET: usize = 3;
pub(crate) const INTERNAL_ARGUMENTS: usize = 4;
pub(crate) const INTERNAL_PENDING: usize = 5;
pub(crate) const INTERNAL_GENERATOR: usize = 6;
pub(crate) const INTERNAL_RESERVED: usize = 7;

/// Índice estável de um frame enquanto ele estiver empilhado.
pub type FrameIndex = usize;

/// Tipo de código que ocupa o frame (previsto na ADR 0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// Bytecode executado pelo loop do interpretador.
    Interpreter,
    /// Código gerado pelo JIT baseline.
    BaselineJit,
    /// Código gerado pelo JIT otimizador.
    OptimizedJit,
    /// Frame de entrada de builtin nativo.
    NativeBuiltin,
}

/// Frame de execução: função, `pc`, slots (`0` = acumulador, `1..` = registradores).
#[derive(Debug)]
pub struct Frame {
    function: Rc<FunctionInfo>,
    kind: FrameKind,
    pc: usize,
    /// Slots internos `0..INTERNAL_SLOTS`, acumulador em `INTERNAL_SLOTS` e
    /// registradores a partir de `INTERNAL_SLOTS + 1` (um único buffer raiz).
    slots: SlotArray,
    caller: Option<FrameIndex>,
    pub(crate) scope_depth: u16,
    pub(crate) fault_pc: usize,
    pub(crate) is_construct: bool,
    pub(crate) nested_root: bool,
    pub(crate) pending_super: bool,
    pub(crate) pending_setter: bool,
    pub(crate) module_spec: Option<String>,
    pub(crate) module_placeholder: Value,
    /// Quantidade de argumentos copiados para o buffer do frame.
    pub(crate) arg_count: u16,
    /// O JIT só pode ser tentado na primeira entrada do frame, em `pc == 0`.
    pub(crate) entry_pending: bool,
    /// O OSR foi desligado para um laço deste frame.
    pub(crate) osr_disabled: bool,
}

/// Estado inicial de um frame de chamada.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameState {
    pub(crate) env: Value,
    pub(crate) callee: Value,
    pub(crate) this: Value,
    pub(crate) new_target: Value,
    pub(crate) arguments: Value,
    pub(crate) is_construct: bool,
}

impl Frame {
    /// Função compilada executada por este frame.
    pub fn function(&self) -> &Rc<FunctionInfo> {
        &self.function
    }

    /// Tipo do frame.
    pub fn kind(&self) -> FrameKind {
        self.kind
    }

    /// Program counter atual (deslocamento em bytes).
    pub fn pc(&self) -> usize {
        self.pc
    }

    /// Atualiza o program counter.
    pub fn set_pc(&mut self, pc: usize) {
        self.pc = pc;
    }

    /// Índice do frame chamador, se houver.
    pub fn caller(&self) -> Option<FrameIndex> {
        self.caller
    }

    /// Valor atual do acumulador lógico.
    #[inline]
    pub fn accumulator(&self) -> Value {
        self.slots
            .get(INTERNAL_SLOTS + ACCUMULATOR_SLOT)
            .unwrap_or(Value::UNDEFINED)
    }

    /// Escreve o acumulador lógico.
    #[inline]
    pub fn set_accumulator(&self, value: Value) {
        self.slots.set(INTERNAL_SLOTS + ACCUMULATOR_SLOT, value);
    }

    /// Lê o registrador `index` (base zero, separado do acumulador).
    #[inline]
    pub fn register(&self, index: u16) -> Option<Value> {
        self.slots.get(INTERNAL_SLOTS + 1 + usize::from(index))
    }

    /// Escreve o registrador `index`; retorna `false` fora da faixa.
    #[inline]
    pub fn set_register(&self, index: u16, value: Value) -> bool {
        self.slots
            .set(INTERNAL_SLOTS + 1 + usize::from(index), value)
    }

    /// Quantidade total de slots (acumulador + registradores).
    pub fn slot_count(&self) -> usize {
        1 + usize::from(self.function.reg_count)
    }

    /// Lê o argumento `index` passado na chamada (fora da faixa = `undefined`).
    #[inline]
    pub(crate) fn arg(&self, index: u32) -> Value {
        let index = index as usize;
        if index >= usize::from(self.arg_count) {
            return Value::UNDEFINED;
        }
        let base = INTERNAL_SLOTS + 1 + usize::from(self.function.reg_count);
        self.slots.get(base + index).unwrap_or(Value::UNDEFINED)
    }

    /// Copia os argumentos a partir de `start` (usado por `RestArgs`).
    pub(crate) fn args_from(&self, start: u32) -> Vec<Value> {
        let mut values = Vec::new();
        let base = INTERNAL_SLOTS + 1 + usize::from(self.function.reg_count);
        for index in (start as usize)..usize::from(self.arg_count) {
            values.push(self.slots.get(base + index).unwrap_or(Value::UNDEFINED));
        }
        values
    }

    #[inline]
    pub(crate) fn internal(&self, slot: usize) -> Value {
        self.slots.get(slot).unwrap_or(Value::UNDEFINED)
    }

    #[inline]
    pub(crate) fn set_internal(&self, slot: usize, value: Value) {
        let _ = self.slots.set(slot, value);
    }

    pub(crate) fn env(&self) -> Option<CellId> {
        self.internal(INTERNAL_ENV).as_cell()
    }

    pub(crate) fn set_env(&self, env: Option<CellId>) {
        let value = match env {
            Some(cell) => Value::from_cell(cell),
            None => Value::UNDEFINED,
        };
        self.set_internal(INTERNAL_ENV, value);
    }

    pub(crate) fn callee(&self) -> Value {
        self.internal(INTERNAL_CALLEE)
    }

    pub(crate) fn this(&self) -> Value {
        self.internal(INTERNAL_THIS)
    }

    pub(crate) fn set_this(&self, value: Value) {
        self.set_internal(INTERNAL_THIS, value);
    }

    pub(crate) fn new_target(&self) -> Value {
        self.internal(INTERNAL_NEW_TARGET)
    }

    #[allow(dead_code)]
    pub(crate) fn arguments(&self) -> Value {
        self.internal(INTERNAL_ARGUMENTS)
    }

    pub(crate) fn set_generator(&self, value: Value) {
        self.set_internal(INTERNAL_GENERATOR, value);
    }

    pub(crate) fn generator(&self) -> Value {
        self.internal(INTERNAL_GENERATOR)
    }
}

/// Pilha de frames do interpretador, com raízes de GC compartilhadas.
#[derive(Debug)]
pub struct VmStack {
    frames: Vec<Frame>,
    /// Frames desempilhados guardados para reutilização (os slots continuam
    /// registrados no `RootSet`; evita realocar e registrar a cada chamada).
    pool: Vec<Frame>,
    roots: RootSet,
    limit: usize,
    slot_limit: usize,
    used_slots: usize,
}

/// Máximo de frames mantidos no pool de reutilização.
const RECYCLE_LIMIT: usize = 32;

impl VmStack {
    /// Cria a pilha com limite de frames; o limite de slots usa o padrão.
    pub fn new(roots: RootSet, frame_limit: usize) -> Self {
        Self::with_limits(roots, frame_limit, DEFAULT_SLOT_LIMIT)
    }

    /// Cria a pilha com limites explícitos de frames e de slots.
    pub fn with_limits(roots: RootSet, frame_limit: usize, slot_limit: usize) -> Self {
        Self {
            frames: Vec::new(),
            pool: Vec::new(),
            roots,
            limit: frame_limit,
            slot_limit,
            used_slots: 0,
        }
    }

    /// Limite de frames empilhados.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Limite total de slots vivos.
    pub fn slot_limit(&self) -> usize {
        self.slot_limit
    }

    /// Profundidade atual da pilha de frames.
    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    /// Retorna `true` se não há frames empilhados.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Slots atualmente ocupados por todos os frames.
    pub fn used_slots(&self) -> usize {
        self.used_slots
    }

    /// Frames empilhados do mais antigo ao mais recente.
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// Frame do topo, se houver.
    pub fn top(&self) -> Option<&Frame> {
        self.frames.last()
    }

    /// Frame do topo para alteração do `pc`/cabeçalho.
    pub fn top_mut(&mut self) -> Option<&mut Frame> {
        self.frames.last_mut()
    }

    /// Empilha um frame para `function`; os slots são registrados como raízes.
    ///
    /// Verifica o limite de frames e o limite de slots antes de alocar. O
    /// acumulador e os registradores começam como `undefined`.
    pub fn push(
        &mut self,
        function: Rc<FunctionInfo>,
        caller: Option<FrameIndex>,
    ) -> Result<FrameIndex, RuntimeError> {
        if self.frames.len() >= self.limit {
            return Err(RuntimeError::StackOverflow);
        }
        let slot_count = 1 + usize::from(function.reg_count);
        if self.used_slots.saturating_add(slot_count) > self.slot_limit {
            return Err(RuntimeError::StackOverflow);
        }
        let frame = if let Some(mut frame) = self.take_recycled(INTERNAL_SLOTS + slot_count) {
            frame.function = function;
            frame.caller = caller;
            frame
        } else {
            let slots = self
                .roots
                .slot_array(INTERNAL_SLOTS + slot_count, Value::UNDEFINED);
            Frame {
                function,
                kind: FrameKind::Interpreter,
                pc: 0,
                slots,
                caller,
                scope_depth: 0,
                fault_pc: 0,
                is_construct: false,
                nested_root: false,
                pending_super: false,
                pending_setter: false,
                module_spec: None,
                module_placeholder: Value::UNDEFINED,
                arg_count: 0,
                entry_pending: true,
                osr_disabled: false,
            }
        };
        let index = self.frames.len();
        self.frames.push(frame);
        self.used_slots += slot_count;
        Ok(index)
    }

    /// Empilha um frame de chamada com estado inicial (`env`, `this`, etc.) e
    /// os argumentos crus nos slots do frame.
    pub(crate) fn push_call(
        &mut self,
        function: Rc<FunctionInfo>,
        caller: Option<FrameIndex>,
        state: FrameState,
        nested_root: bool,
        args: &[Value],
    ) -> Result<FrameIndex, RuntimeError> {
        if self.frames.len() >= self.limit {
            return Err(RuntimeError::StackOverflow);
        }
        let slot_count = 1 + usize::from(function.reg_count);
        if self.used_slots.saturating_add(slot_count) > self.slot_limit {
            return Err(RuntimeError::StackOverflow);
        }
        let arg_count = u16::try_from(args.len()).unwrap_or(u16::MAX);
        let buffer_len = INTERNAL_SLOTS + slot_count + usize::from(arg_count);
        let frame = if let Some(mut frame) = self.take_recycled(buffer_len) {
            frame.function = function;
            frame.caller = caller;
            frame.is_construct = state.is_construct;
            frame.nested_root = nested_root;
            frame.arg_count = arg_count;
            frame
        } else {
            let slots = self.roots.slot_array(buffer_len, Value::UNDEFINED);
            Frame {
                function,
                kind: FrameKind::Interpreter,
                pc: 0,
                slots,
                caller,
                scope_depth: 0,
                fault_pc: 0,
                is_construct: state.is_construct,
                nested_root,
                pending_super: false,
                pending_setter: false,
                module_spec: None,
                module_placeholder: Value::UNDEFINED,
                arg_count,
                entry_pending: true,
                osr_disabled: false,
            }
        };
        if !args.is_empty() {
            let base = INTERNAL_SLOTS + slot_count;
            for (offset, value) in args.iter().take(usize::from(arg_count)).enumerate() {
                frame.slots.set(base + offset, *value);
            }
        }
        let index = self.frames.len();
        self.frames.push(frame);
        self.used_slots += slot_count;
        let frame = self.top().expect("frame recém-empilhado");
        frame.set_env(state.env.as_cell());
        frame.set_internal(INTERNAL_CALLEE, state.callee);
        frame.set_internal(INTERNAL_THIS, state.this);
        frame.set_internal(INTERNAL_NEW_TARGET, state.new_target);
        frame.set_internal(INTERNAL_ARGUMENTS, state.arguments);
        Ok(index)
    }

    /// Reempilha um frame suspenso (geradores), restaurando seus slots.
    pub(crate) fn push_frame(&mut self, frame: Frame) -> Result<(), RuntimeError> {
        if self.frames.len() >= self.limit {
            return Err(RuntimeError::StackOverflow);
        }
        let slot_count = frame.slot_count();
        if self.used_slots.saturating_add(slot_count) > self.slot_limit {
            return Err(RuntimeError::StackOverflow);
        }
        self.used_slots += slot_count;
        self.frames.push(frame);
        Ok(())
    }

    /// Desempilha e devolve o frame do topo; seus slots deixam de ser raízes
    /// quando o frame devolvido for destruído.
    pub fn pop(&mut self) -> Option<Frame> {
        let frame = self.frames.pop()?;
        self.used_slots = self.used_slots.saturating_sub(frame.slot_count());
        Some(frame)
    }

    /// Tira do pool um frame cujo buffer de slots comporte `buffer_len` e
    /// devolve o frame já zerado (slots `undefined`, campos padrão).
    fn take_recycled(&mut self, buffer_len: usize) -> Option<Frame> {
        let pos = self
            .pool
            .iter()
            .position(|frame| frame.slots.len() >= buffer_len)?;
        let mut frame = self.pool.swap_remove(pos);
        frame.slots.fill(Value::UNDEFINED);
        frame.kind = FrameKind::Interpreter;
        frame.pc = 0;
        frame.scope_depth = 0;
        frame.fault_pc = 0;
        frame.is_construct = false;
        frame.nested_root = false;
        frame.pending_super = false;
        frame.pending_setter = false;
        frame.module_spec = None;
        frame.module_placeholder = Value::UNDEFINED;
        frame.arg_count = 0;
        frame.entry_pending = true;
        frame.osr_disabled = false;
        Some(frame)
    }

    /// Guarda um frame desempilhado para reutilização. Se o pool estiver cheio,
    /// o frame é descartado (e seus slots saem das raízes do GC).
    pub(crate) fn recycle(&mut self, frame: Frame) {
        if self.pool.len() < RECYCLE_LIMIT {
            self.pool.push(frame);
        }
    }

    /// Desempilha todos os frames, liberando seus slots das raízes do GC.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.pool.clear();
        self.used_slots = 0;
    }

    /// Conjunto de raízes compartilhado com os frames.
    pub fn roots(&self) -> &RootSet {
        &self.roots
    }
}
