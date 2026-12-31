//! Registros de ambiente (escopos l�xicos, `var`, blocos e `with`).
//!
//! Cada ambiente � uma c�lula de payload pr�prio no heap (`EnvData`), com
//! metadados diretos (pai, `with`, `var`) e um mapa de liga��es nomeadas. O
//! payload � rastreado pelo GC como qualquer outra c�lula, mas o acesso a
//! nomes n�o passa por shapes/chaves ocultas nem aloca `PropertyKey`.

use std::any::Any;
use std::collections::HashMap;

use atom_gc::Tracer;
use atom_objects::{BuiltinPayload, HeapCell};
use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::runtime::Runtime;

/// Estado de uma liga��o lida do ambiente.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BindingSnapshot {
    pub value: Value,
    pub initialized: bool,
    pub mutable: bool,
}

#[derive(Debug, Clone, Copy)]
struct Binding {
    value: Value,
    initialized: bool,
    mutable: bool,
}

/// Dados de um registro de ambiente.
#[derive(Debug)]
pub(crate) struct EnvData {
    parent: Option<CellId>,
    with_object: Option<Value>,
    is_var: bool,
    /// Chave do escopo compilado (0 = ambiente só por nome).
    pub(crate) scope_key: u16,
    /// Slots indexados de ligações estáticas (A.2), iniciados com `EMPTY` (TDZ).
    pub(crate) slots: Vec<Value>,
    bindings: HashMap<Vec<u16>, Binding>,
}

impl BuiltinPayload for EnvData {
    fn trace(&self, tracer: &mut Tracer) {
        if let Some(parent) = self.parent {
            tracer.mark_value(Value::from_cell(parent));
        }
        if let Some(with_object) = self.with_object {
            tracer.mark_value(with_object);
        }
        for value in &self.slots {
            tracer.mark_value(*value);
        }
        for binding in self.bindings.values() {
            tracer.mark_value(binding.value);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn env_data(rt: &Runtime, env: CellId) -> Option<&EnvData> {
    match rt.heap.get(env)?.data() {
        HeapCell::Builtin(payload) => payload.as_any().downcast_ref::<EnvData>(),
        _ => None,
    }
}

fn env_data_mut(rt: &mut Runtime, env: CellId) -> Option<&mut EnvData> {
    match rt.heap.get_mut(env)?.data_mut() {
        HeapCell::Builtin(payload) => payload.as_any_mut().downcast_mut::<EnvData>(),
        _ => None,
    }
}

/// Cria um registro de ambiente ligado a `parent`.
pub(crate) fn create_env(
    rt: &mut Runtime,
    parent: Option<CellId>,
    is_var: bool,
    with_object: Option<Value>,
) -> Result<CellId, RuntimeError> {
    let data = EnvData {
        parent,
        with_object,
        is_var,
        scope_key: 0,
        slots: Vec::new(),
        bindings: HashMap::new(),
    };
    let value = rt.heap.alloc(HeapCell::Builtin(Box::new(data)))?;
    value
        .as_cell()
        .ok_or_else(|| RuntimeError::TypeError("registro de ambiente inv�lido".to_string()))
}

/// Cria um registro de ambiente com chave de escopo e tabela de slots
/// indexada (A.2), além do mapa de nomes para o que ficou dinâmico.
pub(crate) fn create_env_slots(
    rt: &mut Runtime,
    parent: Option<CellId>,
    is_var: bool,
    with_object: Option<Value>,
    scope_key: u16,
    slot_count: usize,
) -> Result<CellId, RuntimeError> {
    let data = EnvData {
        parent,
        with_object,
        is_var,
        scope_key,
        slots: if slot_count == 0 {
            Vec::new()
        } else {
            vec![Value::EMPTY; slot_count]
        },
        bindings: HashMap::new(),
    };
    let value = rt.heap.alloc(HeapCell::Builtin(Box::new(data)))?;
    value
        .as_cell()
        .ok_or_else(|| RuntimeError::TypeError("registro de ambiente invalido".to_string()))
}

/// Procura o ambiente com a chave de escopo dada subindo a cadeia de pais.
pub(crate) fn find_slot_env(rt: &Runtime, start: CellId, key: u16) -> Option<CellId> {
    let mut current = Some(start);
    let mut guard = 0;
    while let Some(env) = current {
        if guard > 4096 {
            break;
        }
        guard += 1;
        let data = env_data(rt, env)?;
        if data.scope_key == key && !data.slots.is_empty() {
            return Some(env);
        }
        current = data.parent;
    }
    None
}

/// Le o slot indexado do ambiente dado (sem checar TDZ).
pub(crate) fn slot_get(rt: &Runtime, env: CellId, slot: u16) -> Option<Value> {
    env_data(rt, env)?.slots.get(usize::from(slot)).copied()
}

/// Grava o slot indexado do ambiente dado.
pub(crate) fn slot_set(rt: &mut Runtime, env: CellId, slot: u16, value: Value) -> bool {
    if let Some(data) = env_data_mut(rt, env)
        && let Some(entry) = data.slots.get_mut(usize::from(slot))
    {
        *entry = value;
        return true;
    }
    false
}

pub(crate) fn parent_of(rt: &Runtime, env: CellId) -> Option<CellId> {
    env_data(rt, env)?.parent
}

/// Resultado de um passo pela cadeia de ambientes para um nome.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EnvStep {
    pub with_object: Option<Value>,
    pub binding: Option<BindingSnapshot>,
    pub parent: Option<CellId>,
}

/// Obt�m objeto de `with`, liga��o local e pai em uma �nica consulta.
pub(crate) fn step(rt: &Runtime, env: CellId, name: &[u16]) -> Option<EnvStep> {
    let data = env_data(rt, env)?;
    Some(EnvStep {
        with_object: data.with_object,
        binding: data.bindings.get(name).map(|binding| BindingSnapshot {
            value: binding.value,
            initialized: binding.initialized,
            mutable: binding.mutable,
        }),
        parent: data.parent,
    })
}

/// Sobe a cadeia at� o ambiente de `var` mais pr�ximo (inclui o pr�prio).
pub(crate) fn var_scope(rt: &Runtime, env: CellId) -> CellId {
    let mut current = env;
    for _ in 0..4096 {
        let Some(data) = env_data(rt, current) else {
            return current;
        };
        if data.is_var {
            return current;
        }
        match data.parent {
            Some(parent) => current = parent,
            None => return current,
        }
    }
    current
}

/// Cria uma liga��o no ambiente dado se ainda n�o existir.
pub(crate) fn declare_binding(
    rt: &mut Runtime,
    env: CellId,
    name: &[u16],
    mutable: bool,
    initialized: bool,
    value: Value,
) -> Result<(), RuntimeError> {
    let Some(data) = env_data_mut(rt, env) else {
        return Err(RuntimeError::TypeError("ambiente inv�lido".to_string()));
    };
    if data.bindings.contains_key(name) {
        return Ok(());
    }
    data.bindings.insert(
        name.to_vec(),
        Binding {
            value,
            initialized,
            mutable,
        },
    );
    if Some(env) == rt.global_env || rt.eval_depth > 0 {
        rt.bump_global_version();
    }
    Ok(())
}

pub(crate) fn set_binding_value(
    rt: &mut Runtime,
    env: CellId,
    name: &[u16],
    value: Value,
) -> Result<(), RuntimeError> {
    let Some(data) = env_data_mut(rt, env) else {
        return Err(RuntimeError::TypeError("ambiente inv�lido".to_string()));
    };
    let inserted = if let Some(binding) = data.bindings.get_mut(name) {
        binding.value = value;
        false
    } else {
        data.bindings.insert(
            name.to_vec(),
            Binding {
                value,
                initialized: true,
                mutable: true,
            },
        );
        true
    };
    if inserted && (Some(env) == rt.global_env || rt.eval_depth > 0) {
        rt.bump_global_version();
    }
    Ok(())
}

pub(crate) fn mark_initialized(
    rt: &mut Runtime,
    env: CellId,
    name: &[u16],
) -> Result<(), RuntimeError> {
    if let Some(binding) = env_data_mut(rt, env).and_then(|data| data.bindings.get_mut(name)) {
        binding.initialized = true;
    }
    Ok(())
}

/// Procura uma liga��o em `env` e nos ancestrais (sem objetos de `with`).
pub(crate) fn find_binding(
    rt: &Runtime,
    start: CellId,
    name: &[u16],
) -> Option<(CellId, BindingSnapshot)> {
    let mut current = Some(start);
    let mut guard = 0;
    while let Some(env) = current {
        if guard > 4096 {
            break;
        }
        guard += 1;
        let step = step(rt, env, name)?;
        if let Some(binding) = step.binding {
            return Some((env, binding));
        }
        current = step.parent;
    }
    None
}

/// Procura o ambiente que cont�m o objeto de `with` (para `TypeofName`/`with`).
#[allow(dead_code)]
pub(crate) fn env_chain(rt: &Runtime, start: CellId) -> Vec<CellId> {
    let mut chain = Vec::new();
    let mut current = Some(start);
    while let Some(env) = current {
        if chain.len() > 4096 {
            break;
        }
        chain.push(env);
        current = parent_of(rt, env);
    }
    chain
}
