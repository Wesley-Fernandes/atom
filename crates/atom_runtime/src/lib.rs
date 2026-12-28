//! Runtime do ATOM (RT-02 a RT-10): event loop com fases do Node e threadpool,
//! timers (`nextTick`, `setTimeout`, `setInterval`, `setImmediate`), loader ESM/CJS,
//! cache de bytecode em disco, resolução sem extensão e modo `watch` / `--hot`.

#![allow(clippy::collapsible_if)]

pub mod cache;
pub mod event_loop;
pub mod inspector;
pub mod loader;
pub mod timers;
pub mod watch;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use atom_vm::{Value, VmContext, VmError};

use crate::cache::BytecodeCache;
use crate::event_loop::EventLoop;
use crate::loader::{ModuleLoader, resolve_module_path};
use crate::timers::{install_timers, run_event_loop};

/// Runtime completo que combina [`VmContext`], [`EventLoop`], [`ModuleLoader`] e [`BytecodeCache`].
pub struct AtomRuntime {
    pub ctx: VmContext,
    pub event_loop: EventLoop,
    pub loader: ModuleLoader,
    pub cache: BytecodeCache,
}

impl AtomRuntime {
    pub fn new(cache_dir: Option<PathBuf>) -> Result<Self, VmError> {
        let mut ctx = VmContext::new()?;
        install_timers(&mut ctx)?;
        crate::loader::install_cjs_require(&mut ctx)?;
        Ok(Self {
            ctx,
            event_loop: EventLoop::new(),
            loader: ModuleLoader::new(),
            cache: BytecodeCache::new(cache_dir),
        })
    }

    /// Executa um arquivo de entrada (com ou sem extensão) e roda o event loop até drenar.
    pub fn run_entry(&mut self, entry: &str, base_dir: &Path) -> Result<Value, VmError> {
        let path = resolve_module_path(entry, base_dir)?;
        let res = self.loader.load_file(&mut self.ctx, &path)?;
        self.event_loop
            .set_io_poll(&mut self.ctx, "__atom_poll_io")?;
        run_event_loop(&mut self.event_loop, &mut self.ctx)?;
        Ok(res)
    }

    /// Avalia um trecho de código (para `-e` / `-p`) e drena o event loop.
    pub fn eval_code(&mut self, code: &str, print_expr: bool) -> Result<Option<String>, VmError> {
        let val = if print_expr {
            self.ctx.eval_expression_no_drain(code)?
        } else {
            self.ctx.eval_script_no_drain(code)?
        };
        self.event_loop
            .set_io_poll(&mut self.ctx, "__atom_poll_io")?;
        run_event_loop(&mut self.event_loop, &mut self.ctx)?;
        if print_expr {
            Ok(Some(self.ctx.format_value(val)?))
        } else {
            Ok(None)
        }
    }
}
