use atom_vm::{VmContext, VmError};

/// Instala o registro global `require` para módulos `node:*` e aliases sem prefixo.
pub fn install_node_require(ctx: &mut VmContext) -> Result<(), VmError> {
    ctx.eval_script(
        r#"
        globalThis.__nodeModules = globalThis.__nodeModules || {};
        globalThis.require = function require(id) {
            const name = String(id).startsWith("node:") ? String(id).slice(5) : String(id);
            if (Object.prototype.hasOwnProperty.call(globalThis.__nodeModules, name)) {
                return globalThis.__nodeModules[name];
            }
            throw new Error("Cannot find module '" + id + "'");
        };
        "#,
    )?;
    Ok(())
}
