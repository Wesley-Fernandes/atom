//! Biblioteca padrão ECMAScript do ATOM (STD-01 a STD-12).
//!
//! Implementa os intrínsecos sobre a trait [`atom_objects::BuiltinHost`], sem
//! importar `atom_interp` e sem usar `unsafe`.

#![allow(
    dead_code,
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::wrong_self_convention
)]

mod helpers;
mod std01_core;
mod std01_object;
mod std01_object_annexb;
mod std02_number_math_bigint;
mod std03_string;
mod std04_array;
mod std05_collections;
mod std05_iter;
mod std06_regexp;
mod std07_json;
mod std08_date_temporal;
pub mod std09_buffers;
mod std10_proxy_reflect;
mod std11_intl;

#[cfg(test)]
mod test_host;
#[cfg(test)]
mod tests;

use atom_objects::{BuiltinHost, HostError};

/// Instala toda a biblioteca padrão ECMAScript no host informado.
pub fn install(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let _ = host.intrinsics_mut();
    std01_object::install_object(host)?;
    std01_core::install_core(host)?;
    std02_number_math_bigint::install_number_math_bigint(host)?;
    std03_string::install_string(host)?;
    std04_array::install_array(host)?;
    std05_collections::install_collections(host)?;
    std06_regexp::install_regexp(host)?;
    std07_json::install_json(host)?;
    std08_date_temporal::install_date_temporal(host)?;
    std09_buffers::install_buffers(host)?;
    std10_proxy_reflect::install_proxy_reflect(host)?;
    std11_intl::install_intl(host)?;
    Ok(())
}
