use atom_vm::{VmContext, VmError};

/// Instala o registro global `require` para módulos `node:*`, aliases sem prefixo e fallback para pacotes npm/arquivos.
pub fn install_node_require(ctx: &mut VmContext) -> Result<(), VmError> {
    ctx.eval_script(
        r#"
        globalThis.__nodeModules = globalThis.__nodeModules || {};
        globalThis.global = globalThis;
        globalThis.require = function require(id) {
            const raw = String(id);
            const name = raw.startsWith("node:") || raw.startsWith("atom:")
                ? raw.slice(5)
                : raw;
            if (Object.prototype.hasOwnProperty.call(globalThis.__nodeModules, name)) {
                return globalThis.__nodeModules[name];
            }
            if (typeof globalThis.__atom_require === "function") {
                return globalThis.__atom_require(raw);
            }
            throw new Error("Cannot find module '" + id + "'");
        };
        "#,
    )?;
    Ok(())
}
