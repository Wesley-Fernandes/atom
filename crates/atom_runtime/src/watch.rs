use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, SystemTime};

use atom_vm::{VmContext, VmError};

use crate::loader::ModuleLoader;

/// Estado de observação de arquivos com debounce e filtro fora de `node_modules`.
pub struct WatchState {
    pub entry_arg: String,
    pub env_files: Vec<PathBuf>,
    pub mtimes: HashMap<PathBuf, SystemTime>,
    pub debounce: Duration,
}

impl WatchState {
    pub fn new(entry_arg: &str, env_files: Vec<PathBuf>) -> Self {
        Self {
            entry_arg: entry_arg.to_string(),
            env_files,
            mtimes: HashMap::new(),
            debounce: Duration::from_millis(80),
        }
    }

    pub fn track_files(&mut self, files: &[PathBuf]) {
        for f in files {
            if f.components().any(|c| c.as_os_str() == "node_modules") {
                continue;
            }
            if let Ok(meta) = std::fs::metadata(f) {
                if let Ok(modified) = meta.modified() {
                    self.mtimes.entry(f.clone()).or_insert(modified);
                }
            }
        }
        for env in &self.env_files {
            if let Ok(meta) = std::fs::metadata(env) {
                if let Ok(modified) = meta.modified() {
                    self.mtimes.entry(env.clone()).or_insert(modified);
                }
            }
        }
    }

    /// Retorna `true` se algum arquivo observado mudou ou se surgiu um `.ts` ao lado de `.js`.
    pub fn poll_changes(&mut self, current_entry: &Path) -> bool {
        let mut changed = false;
        for (path, prev) in &mut self.mtimes {
            if let Ok(meta) = std::fs::metadata(path) {
                if let Ok(modified) = meta.modified() {
                    if modified > *prev {
                        *prev = modified;
                        changed = true;
                    }
                }
            }
        }
        // RT-09: criar `index.ts` ao lado do `index.js` em execução troca a entrada.
        if current_entry.extension().and_then(|e| e.to_str()) == Some("js") {
            let ts_sibling = current_entry.with_extension("ts");
            if ts_sibling.is_file() {
                changed = true;
            }
        }
        changed
    }
}

/// Supervisor de processo filho para `atom watch` (RT-09).
pub struct ChildSupervisor {
    child: Option<Child>,
}

impl ChildSupervisor {
    pub fn new() -> Self {
        Self { child: None }
    }

    pub fn spawn(&mut self, exe: &Path, args: &[String]) -> std::io::Result<()> {
        self.stop();
        let child = Command::new(exe).args(args).spawn()?;
        self.child = Some(child);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ChildSupervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Default for ChildSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

/// Recarregamento a quente (`--hot`, RT-10): limpa caches de módulos e timers antigos
/// preservando `globalThis` no mesmo [`VmContext`].
pub fn hot_reload_module(
    ctx: &mut VmContext,
    loader: &mut ModuleLoader,
    ev: &mut crate::event_loop::EventLoop,
    entry: &Path,
) -> Result<(), VmError> {
    // Limpa timers/immediates antigos para não duplicar em reload
    let ids: Vec<u64> = ev.timers.iter().map(|r| r.0.id).collect();
    for id in ids {
        ev.cancel_timer(id);
    }
    let imm_ids: Vec<u64> = ev.immediates.iter().map(|i| i.id).collect();
    for id in imm_ids {
        ev.cancel_immediate(id);
    }
    loader.cjs_cache.clear();
    loader.esm_cache.clear();
    let _ = loader.load_file(ctx, entry)?;
    Ok(())
}
