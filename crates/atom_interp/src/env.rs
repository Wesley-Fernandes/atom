//! Registros de ambiente (escopos léxicos, `var`, blocos e `with`).
//!
//! Cada ambiente é um objeto interno do heap com slots ocultos: marcador de
//! escopo, pai, objeto de `with`, indicador de escopo de `var` e ligações
//! nomeadas (`b:` valor, `i:` inicializado, `c:` constante).

use atom_value::{CellId, Value};

use crate::RuntimeError;
use crate::object::{
    alloc_internal_object, binding_key, hidden_get, hidden_get_key, hidden_set, hidden_set_key,
};
use crate::runtime::Runtime;

/// Estado de uma ligação lida do ambiente.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BindingSnapshot {
    pub value: Value,
    pub initialized: bool,
    pub mutable: bool,
}

/// Cria um registro de ambiente ligado a `parent`.
pub(crate) fn create_env(
    rt: &mut Runtime,
    parent: Option<CellId>,
    is_var: bool,
    with_object: Option<Value>,
) -> Result<CellId, RuntimeError> {
    let proto = rt.intrinsics.object_proto;
    let (value, cell) = alloc_internal_object(rt, proto)?;
    hidden_set(rt, value, "scope", Value::TRUE)?;
    let parent_value = match parent {
        Some(parent) => Value::from_cell(parent),
        None => Value::UNDEFINED,
    };
    hidden_set(rt, value, "parent", parent_value)?;
    hidden_set(rt, value, "with", with_object.unwrap_or(Value::UNDEFINED))?;
    hidden_set(rt, value, "var", Value::from_bool(is_var))?;
    Ok(cell)
}

fn env_value(env: CellId) -> Value {
    Value::from_cell(env)
}

pub(crate) fn parent_of(rt: &Runtime, env: CellId) -> Option<CellId> {
    hidden_get(rt, env_value(env), "parent")?.as_cell()
}

pub(crate) fn with_object(rt: &Runtime, env: CellId) -> Option<Value> {
    let value = hidden_get(rt, env_value(env), "with")?;
    if value.is_undefined() {
        None
    } else {
        Some(value)
    }
}

pub(crate) fn is_var_scope(rt: &Runtime, env: CellId) -> bool {
    hidden_get(rt, env_value(env), "var") == Some(Value::TRUE)
}

/// Sobe a cadeia até o ambiente de `var` mais próximo (inclui o próprio).
pub(crate) fn var_scope(rt: &Runtime, env: CellId) -> CellId {
    let mut current = env;
    for _ in 0..4096 {
        if is_var_scope(rt, current) {
            return current;
        }
        match parent_of(rt, current) {
            Some(parent) => current = parent,
            None => return current,
        }
    }
    current
}

pub(crate) fn has_own_binding(rt: &Runtime, env: CellId, name: &[u16]) -> bool {
    hidden_get_key(rt, env_value(env), &binding_key(b'b', name)).is_some()
}

pub(crate) fn get_binding(rt: &Runtime, env: CellId, name: &[u16]) -> Option<BindingSnapshot> {
    let value = hidden_get_key(rt, env_value(env), &binding_key(b'b', name))?;
    let initialized =
        hidden_get_key(rt, env_value(env), &binding_key(b'i', name)) != Some(Value::FALSE);
    let mutable = hidden_get_key(rt, env_value(env), &binding_key(b'c', name)) != Some(Value::TRUE);
    Some(BindingSnapshot {
        value,
        initialized,
        mutable,
    })
}

/// Cria uma ligação no ambiente dado se ainda não existir.
pub(crate) fn declare_binding(
    rt: &mut Runtime,
    env: CellId,
    name: &[u16],
    mutable: bool,
    initialized: bool,
    value: Value,
) -> Result<(), RuntimeError> {
    if has_own_binding(rt, env, name) {
        return Ok(());
    }
    let env_value = env_value(env);
    let guard = rt.roots.pin(value);
    hidden_set_key(rt, env_value, binding_key(b'b', name), value)?;
    hidden_set_key(
        rt,
        env_value,
        binding_key(b'i', name),
        Value::from_bool(initialized),
    )?;
    hidden_set_key(
        rt,
        env_value,
        binding_key(b'c', name),
        Value::from_bool(!mutable),
    )?;
    drop(guard);
    Ok(())
}

pub(crate) fn set_binding_value(
    rt: &mut Runtime,
    env: CellId,
    name: &[u16],
    value: Value,
) -> Result<(), RuntimeError> {
    let env_value = env_value(env);
    let guard = rt.roots.pin(value);
    hidden_set_key(rt, env_value, binding_key(b'b', name), value)?;
    drop(guard);
    Ok(())
}

pub(crate) fn mark_initialized(
    rt: &mut Runtime,
    env: CellId,
    name: &[u16],
) -> Result<(), RuntimeError> {
    hidden_set_key(rt, env_value(env), binding_key(b'i', name), Value::TRUE)
}

/// Procura uma ligação em `env` e nos ancestrais (sem objetos de `with`).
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
        if let Some(snapshot) = get_binding(rt, env, name) {
            return Some((env, snapshot));
        }
        current = parent_of(rt, env);
    }
    None
}

/// Procura o ambiente que contém o objeto de `with` (para `TypeofName`/`with`).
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
