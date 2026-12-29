//! Camada de compatibilidade com Node.js 26 (ND-01 a ND-19).
//!
//! Acessa o motor apenas por `atom_vm` e o runtime por `atom_runtime`.

#![allow(clippy::collapsible_if)]

pub mod native_buffer;
pub mod nd01_03;
pub mod nd04_buffer_streams;
pub mod nd06_09_web_path;
pub mod nd07_08_14;
pub mod nd10_13_net_http;
pub mod nd15_19_extras;
pub mod registry;

#[cfg(test)]
mod compat_tests;
#[cfg(test)]
mod tests;

use atom_vm::{VmContext, VmError};

/// Instala todos os módulos `node:*` e APIs globais compatíveis com Node.js 26.
pub fn install_node_compat(ctx: &mut VmContext) -> Result<(), VmError> {
    registry::install_node_require(ctx)?;
    nd01_03::install_nd01_03(ctx)?;
    nd04_buffer_streams::install_nd04_05(ctx)?;
    nd06_09_web_path::install_nd06_09(ctx)?;
    nd07_08_14::install_nd07_08_14(ctx)?;
    nd10_13_net_http::install_nd10_13(ctx)?;
    nd15_19_extras::install_nd15_19(ctx)?;
    Ok(())
}
