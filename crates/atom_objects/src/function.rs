use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_gc::{Relocator, Tracer};
use atom_value::Value;

use crate::ObjectData;

/// Bits das propriedades criadas sob demanda em funções.
pub const LAZY_NAME: u8 = 1;
pub const LAZY_LENGTH: u8 = 2;
pub const LAZY_PROTOTYPE: u8 = 4;

/// Dados de uma função: campos diretos de chamada mais as propriedades
/// comuns (shape, slots, modo dicionário) que toda função também aceita.
#[derive(Debug)]
pub struct FunctionData {
    props: ObjectData,
    code: Option<Rc<FunctionInfo>>,
    env: Value,
    this: Value,
    home: Value,
    new_target: Value,
    native_id: Option<i32>,
    ctor: bool,
    lazy: u8,
}

impl FunctionData {
    /// Cria os dados de uma função compilada ou nativa.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        code: Option<Rc<FunctionInfo>>,
        env: Value,
        this: Value,
        home: Value,
        new_target: Value,
        native_id: Option<i32>,
        ctor: bool,
    ) -> Self {
        Self {
            props: ObjectData::new(),
            code,
            env,
            this,
            home,
            new_target,
            native_id,
            ctor,
            lazy: 0,
        }
    }

    /// Bits das propriedades `name`, `length` e `prototype` ainda não criadas.
    pub fn lazy_props(&self) -> u8 {
        self.lazy
    }

    /// Define os bits das propriedades pendentes.
    pub fn set_lazy_props(&mut self, mask: u8) {
        self.lazy = mask;
    }

    /// Marca uma propriedade pendente como já materializada ou removida.
    pub fn clear_lazy_props(&mut self, bit: u8) {
        self.lazy &= !bit;
    }

    /// Propriedades comuns da função.
    pub fn props(&self) -> &ObjectData {
        &self.props
    }

    /// Propriedades comuns da função para escrita.
    pub fn props_mut(&mut self) -> &mut ObjectData {
        &mut self.props
    }

    /// Código compilado (ou `None` para função nativa).
    pub fn code(&self) -> Option<&Rc<FunctionInfo>> {
        self.code.as_ref()
    }

    /// Ambiente capturado na criação da closure.
    pub fn env(&self) -> Value {
        self.env
    }

    /// `this` capturado (funções arrow).
    pub fn this(&self) -> Value {
        self.this
    }

    /// Objeto base de `super` (métodos e construtores).
    pub fn home(&self) -> Value {
        self.home
    }

    /// Define o objeto base de `super` diretamente.
    pub fn set_home(&mut self, home: Value) {
        self.home = home;
    }

    /// `new.target` capturado (funções arrow).
    pub fn new_target(&self) -> Value {
        self.new_target
    }

    /// Identificador da função nativa, quando houver.
    pub fn native_id(&self) -> Option<i32> {
        self.native_id
    }

    /// `true` se a função pode ser usada com `new`.
    pub fn is_constructable(&self) -> bool {
        self.ctor
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer) {
        self.props.trace(tracer);
        for value in [self.env, self.this, self.home, self.new_target] {
            tracer.mark_value(value);
        }
    }

    pub(crate) fn update_refs(&mut self, relocator: &Relocator) {
        self.props.update_refs(relocator);
        for value in [
            &mut self.env,
            &mut self.this,
            &mut self.home,
            &mut self.new_target,
        ] {
            *value = relocator.resolve_value(*value);
        }
    }
}
