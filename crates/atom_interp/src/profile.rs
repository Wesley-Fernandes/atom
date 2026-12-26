use std::collections::HashMap;
use std::time::Instant;

/// Contadores de execução por função para guiar tiering, OSR e profiling (OPT-01).
#[derive(Debug, Clone, Default)]
pub struct FunctionProfile {
    pub name: String,
    pub calls: u64,
    pub back_edges: u64,
    pub total_ns: u128,
}

/// Coletor leve de profiling do interpretador (compatível com `samply` / relatórios).
#[derive(Debug, Default)]
pub struct Profiler {
    pub enabled: bool,
    pub entries: HashMap<String, FunctionProfile>,
}

impl Profiler {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            entries: HashMap::new(),
        }
    }

    #[inline]
    pub fn record_call(&mut self, name: &str) {
        if !self.enabled {
            return;
        }
        let entry = self
            .entries
            .entry(name.to_string())
            .or_insert_with(|| FunctionProfile {
                name: name.to_string(),
                ..Default::default()
            });
        entry.calls += 1;
    }

    #[inline]
    pub fn record_back_edge(&mut self, name: &str) {
        if !self.enabled {
            return;
        }
        let entry = self
            .entries
            .entry(name.to_string())
            .or_insert_with(|| FunctionProfile {
                name: name.to_string(),
                ..Default::default()
            });
        entry.back_edges += 1;
    }

    pub fn record_duration(&mut self, name: &str, start: Instant) {
        if !self.enabled {
            return;
        }
        let elapsed = start.elapsed().as_nanos();
        let entry = self
            .entries
            .entry(name.to_string())
            .or_insert_with(|| FunctionProfile {
                name: name.to_string(),
                ..Default::default()
            });
        entry.total_ns += elapsed;
    }

    /// Retorna as funções mais quentes ordenadas por `(calls + back_edges)` decrescente.
    pub fn hot_functions(&self, limit: usize) -> Vec<FunctionProfile> {
        let mut list: Vec<FunctionProfile> = self.entries.values().cloned().collect();
        list.sort_by(|a, b| {
            let ha = a.calls + a.back_edges;
            let hb = b.calls + b.back_edges;
            hb.cmp(&ha).then_with(|| b.total_ns.cmp(&a.total_ns))
        });
        list.truncate(limit);
        list
    }

    pub fn format_report(&self, limit: usize) -> String {
        let hot = self.hot_functions(limit);
        let mut out = String::from("Hot functions report:\n");
        for item in hot {
            out.push_str(&format!(
                "  {}: calls={}, loops={}, time_us={}\n",
                item.name,
                item.calls,
                item.back_edges,
                item.total_ns / 1000
            ));
        }
        out
    }
}
