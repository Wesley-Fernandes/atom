//! Implementação Node-API (N-API) do ATOM: carregamento de `.node` e funções `napi_*` (NA-01 a NA-05).

#![allow(clippy::missing_safety_doc)]

pub mod env;
pub mod loader;
pub mod scopes;
pub mod types;
pub mod values;

#[cfg(test)]
mod tests;

pub use env::NapiEnv;
pub use loader::{
    init_in_process_module, load_node_addon, napi_module_register, resolve_napi_symbol,
};
pub use values::install_napi_dispatcher;
