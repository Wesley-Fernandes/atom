//! Pilha lógica de execução: frames explícitos, slots enraizados no GC e
//! limite de profundidade (ADR 0004).
//!
//! Nenhum frame usa a pilha nativa do Rust; chamadas JavaScript futuras
//! empilham novos frames nesta mesma estrutura e o loop do interpretador
//! continua iterativo.

use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_gc::{RootArray, RootSet};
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
    slots: RootArray,
    internal: RootArray,
    caller: Option<FrameIndex>,
    pub(crate) scope_depth: u16,
    pub(crate) fault_pc: usize,
    pub(crate) is_construct: bool,
    pub(crate) nested_root: bool,
    pub(crate) pending_super: bool,
    pub(crate) pending_setter: bool,
    pub(crate) module_spec: Option<String>,
    pub(crate) module_placeholder: Value,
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
    pub fn accumulator(&self) -> Value {
        self.slots.get(ACCUMULATOR_SLOT).unwrap_or(Value::UNDEFINED)
    }

    /// Escreve o acumulador lógico.
    pub fn set_accumulator(&self, value: Value) {
        self.slots.set(ACCUMULATOR_SLOT, value);
    }

    /// Lê o registrador `index` (base zero, separado do acumulador).
    pub fn register(&self, index: u16) -> Option<Value> {
        self.slots.get(usize::from(index) + 1)
    }

    /// Escreve o registrador `index`; retorna `false` fora da faixa.
    pub fn set_register(&self, index: u16, value: Value) -> bool {
        self.slots.set(usize::from(index) + 1, value)
    }

    /// Quantidade total de slots (acumulador + registradores).
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn internal(&self, slot: usize) -> Value {
        self.internal.get(slot).unwrap_or(Value::UNDEFINED)
    }

    pub(crate) fn set_internal(&self, slot: usize, value: Value) {
        self.internal.set(slot, value);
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
    roots: RootSet,
    limit: usize,
    slot_limit: usize,
    used_slots: usize,
}

impl VmStack {
    /// Cria a pilha com limite de frames; o limite de slots usa o padrão.
    pub fn new(roots: RootSet, frame_limit: usize) -> Self {
        Self::with_limits(roots, frame_limit, DEFAULT_SLOT_LIMIT)
    }

    /// Cria a pilha com limites explícitos de frames e de slots.
    pub fn with_limits(roots: RootSet, frame_limit: usize, slot_limit: usize) -> Self {
        Self {
            frames: Vec::new(),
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
        let internal = self.roots.rooted_array(INTERNAL_SLOTS, Value::UNDEFINED);
        let slots = self.roots.rooted_array(slot_count, Value::UNDEFINED);
        let index = self.frames.len();
        self.frames.push(Frame {
            function,
            kind: FrameKind::Interpreter,
            pc: 0,
            slots,
            internal,
            caller,
            scope_depth: 0,
            fault_pc: 0,
            is_construct: false,
            nested_root: false,
            pending_super: false,
            pending_setter: false,
            module_spec: None,
            module_placeholder: Value::UNDEFINED,
        });
        self.used_slots += slot_count;
        Ok(index)
    }

    /// Empilha um frame de chamada com estado inicial (`env`, `this`, etc.).
    pub(crate) fn push_call(
        &mut self,
        function: Rc<FunctionInfo>,
        caller: Option<FrameIndex>,
        state: FrameState,
        nested_root: bool,
    ) -> Result<FrameIndex, RuntimeError> {
        let index = self.push(function, caller)?;
        let frame = self.top().expect("frame recém-empilhado");
        frame.set_env(state.env.as_cell());
        frame.set_internal(INTERNAL_CALLEE, state.callee);
        frame.set_internal(INTERNAL_THIS, state.this);
        frame.set_internal(INTERNAL_NEW_TARGET, state.new_target);
        frame.set_internal(INTERNAL_ARGUMENTS, state.arguments);
        if let Some(top) = self.top_mut() {
            top.is_construct = state.is_construct;
            top.nested_root = nested_root;
        }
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

    /// Desempilha todos os frames, liberando seus slots das raízes do GC.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.used_slots = 0;
    }

    /// Conjunto de raízes compartilhado com os frames.
    pub fn roots(&self) -> &RootSet {
        &self.roots
    }
}
