use std::collections::{HashMap, HashSet};

/// Breakpoint registrado pelo Chrome DevTools Protocol (REL-03).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breakpoint {
    pub id: String,
    pub url: String,
    pub line: u32,
    pub column: u32,
}

/// Sessão de depuração compatível com Chrome DevTools Protocol (CDP) para `.js` e `.ts`.
#[derive(Debug, Default)]
pub struct InspectorSession {
    pub enabled: bool,
    pub paused: bool,
    pub breakpoints: HashMap<String, Breakpoint>,
    pub next_bp_id: u64,
    pub paused_location: Option<(String, u32, u32)>,
    pub source_maps: HashSet<String>,
}

impl InspectorSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Processa uma mensagem JSON-RPC do Chrome DevTools e retorna a resposta JSON.
    pub fn handle_cdp_message(&mut self, id: u64, method: &str, url: &str, line: u32) -> String {
        match method {
            "Debugger.enable" => {
                self.enabled = true;
                format!("{{\"id\":{id},\"result\":{{\"debuggerId\":\"atom-1\"}}}}")
            }
            "Debugger.disable" => {
                self.enabled = false;
                self.breakpoints.clear();
                format!("{{\"id\":{id},\"result\":{{}}}}")
            }
            "Debugger.setBreakpointByUrl" => {
                self.next_bp_id += 1;
                let bp_id = format!("bp-{}", self.next_bp_id);
                let bp = Breakpoint {
                    id: bp_id.clone(),
                    url: url.to_string(),
                    line,
                    column: 0,
                };
                self.breakpoints.insert(bp_id.clone(), bp);
                format!(
                    "{{\"id\":{id},\"result\":{{\"breakpointId\":{:?},\"locations\":[{{\"scriptId\":\"1\",\"lineNumber\":{line},\"columnNumber\":0}}]}}}}",
                    bp_id
                )
            }
            "Debugger.resume" => {
                self.paused = false;
                self.paused_location = None;
                format!("{{\"id\":{id},\"result\":{{}}}}")
            }
            "Debugger.stepOver" => {
                if let Some((ref u, ref mut l, c)) = self.paused_location {
                    *l += 1;
                    let _ = (u, c);
                }
                format!("{{\"id\":{id},\"result\":{{}}}}")
            }
            _ => format!("{{\"id\":{id},\"result\":{{}}}}"),
        }
    }

    /// Verifica se há breakpoint ativo na linha informada (suporta `.ts` e `.js`).
    pub fn should_pause(&mut self, url: &str, line: u32) -> bool {
        if !self.enabled {
            return false;
        }
        let hit = self
            .breakpoints
            .values()
            .any(|bp| bp.url == url && bp.line == line);
        if hit {
            self.paused = true;
            self.paused_location = Some((url.to_string(), line, 0));
        }
        hit
    }
}
