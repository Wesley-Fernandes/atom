//! API pública do motor ATOM: única porta de entrada para o runtime (RT-01).
//!
//! Fornece [`VmContext`] para criar contextos isolados, registrar funções
//! nativas, compilar/executar scripts, expressões e módulos, drenar microtasks
//! e manipular valores e erros JavaScript sem expor o interior do interpretador.

pub mod fuzz;

use std::fmt;
use std::path::Path;
use std::rc::Rc;

use atom_bytecode::FunctionInfo;
use atom_compiler::{compile_expression, compile_module, compile_script};
pub use atom_gc::RootGuard;
pub use atom_interp::JitStats;
use atom_interp::{Interpreter, RuntimeError};
pub use atom_objects::{BuiltinHost, HostError, NativeFn, PropertyDescriptor, PropertyKey};
use atom_parser::{Language, SourceKind, transpile};
pub use atom_value::Value;

/// Erro retornado pela API pública do motor [`VmContext`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    /// Erro de sintaxe ou transpilação.
    Syntax(String),
    /// Erro de tempo de execução ou exceção JavaScript não capturada.
    Runtime(String),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(msg) | Self::Runtime(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for VmError {}

impl From<RuntimeError> for VmError {
    fn from(err: RuntimeError) -> Self {
        Self::Runtime(err.to_string())
    }
}

impl From<HostError> for VmError {
    fn from(err: HostError) -> Self {
        match err {
            HostError::SyntaxError(m) => Self::Syntax(m),
            other => Self::Runtime(other.to_string()),
        }
    }
}

/// Contexto de execução isolado do motor ATOM (um heap por contexto).
pub struct VmContext {
    interp: Interpreter,
    stdlib_installed: bool,
}

/// Snapshot serializável de estado inicial do heap/globais para startup rápido (OPT-11).
#[derive(Debug, Clone, PartialEq)]
pub struct HeapSnapshot {
    pub globals: Vec<(String, f64)>,
    pub string_globals: Vec<(String, String)>,
}

impl HeapSnapshot {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"ATMS");
        out.extend_from_slice(&(self.globals.len() as u32).to_le_bytes());
        for (k, v) in &self.globals {
            out.extend_from_slice(&(k.len() as u32).to_le_bytes());
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.string_globals.len() as u32).to_le_bytes());
        for (k, v) in &self.string_globals {
            out.extend_from_slice(&(k.len() as u32).to_le_bytes());
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(v.as_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, VmError> {
        if bytes.len() < 8 || &bytes[0..4] != b"ATMS" {
            return Err(VmError::Runtime("Snapshot inválido".to_string()));
        }
        let mut pos = 4usize;
        let read_u32 = |pos: &mut usize| -> Result<u32, VmError> {
            if *pos + 4 > bytes.len() {
                return Err(VmError::Runtime("Snapshot truncado".to_string()));
            }
            let v = u32::from_le_bytes([
                bytes[*pos],
                bytes[*pos + 1],
                bytes[*pos + 2],
                bytes[*pos + 3],
            ]);
            *pos += 4;
            Ok(v)
        };
        let n_num = read_u32(&mut pos)? as usize;
        let mut globals = Vec::with_capacity(n_num);
        for _ in 0..n_num {
            let klen = read_u32(&mut pos)? as usize;
            if pos + klen + 8 > bytes.len() {
                return Err(VmError::Runtime("Snapshot truncado".to_string()));
            }
            let k = String::from_utf8_lossy(&bytes[pos..pos + klen]).into_owned();
            pos += klen;
            let val = f64::from_le_bytes(bytes[pos..pos + 8].try_into().expect("8 bytes"));
            pos += 8;
            globals.push((k, val));
        }
        let n_str = read_u32(&mut pos)? as usize;
        let mut string_globals = Vec::with_capacity(n_str);
        for _ in 0..n_str {
            let klen = read_u32(&mut pos)? as usize;
            if pos + klen + 4 > bytes.len() {
                return Err(VmError::Runtime("Snapshot truncado".to_string()));
            }
            let k = String::from_utf8_lossy(&bytes[pos..pos + klen]).into_owned();
            pos += klen;
            let vlen = read_u32(&mut pos)? as usize;
            if pos + vlen > bytes.len() {
                return Err(VmError::Runtime("Snapshot truncado".to_string()));
            }
            let v = String::from_utf8_lossy(&bytes[pos..pos + vlen]).into_owned();
            pos += vlen;
            string_globals.push((k, v));
        }
        Ok(Self {
            globals,
            string_globals,
        })
    }
}

impl VmContext {
    /// Cria um novo contexto com a biblioteca padrão ECMAScript instalada.
    pub fn new() -> Result<Self, VmError> {
        let mut interp = Interpreter::new();
        atom_builtins::install(&mut interp)?;
        Ok(Self {
            interp,
            stdlib_installed: true,
        })
    }

    /// Cria um contexto mínimo sem instalar a biblioteca padrão completa (startup sob demanda, OPT-11).
    pub fn new_minimal() -> Self {
        Self {
            interp: Interpreter::new(),
            stdlib_installed: false,
        }
    }

    /// Instala os intrínsecos da biblioteca padrão sob demanda, se ainda não instalados.
    pub fn ensure_stdlib(&mut self) -> Result<(), VmError> {
        if !self.stdlib_installed {
            atom_builtins::install(&mut self.interp)?;
            self.stdlib_installed = true;
        }
        Ok(())
    }

    /// Restaura um [`HeapSnapshot`] no contexto atual (OPT-11).
    pub fn restore_snapshot(&mut self, snap: &HeapSnapshot) -> Result<(), VmError> {
        for (k, v) in &snap.globals {
            self.set_global(k, Value::from_f64(*v))?;
        }
        for (k, v) in &snap.string_globals {
            let s = self.interp.intern_utf8(v)?;
            self.set_global(k, s)?;
        }
        Ok(())
    }

    /// Acesso à trait [`BuiltinHost`] para manipulação de objetos e valores.
    pub fn host(&self) -> &dyn BuiltinHost {
        &self.interp
    }

    /// Acesso mutável à trait [`BuiltinHost`].
    pub fn host_mut(&mut self) -> &mut dyn BuiltinHost {
        &mut self.interp
    }

    /// Contadores acumulados da integração JIT (compiladas, executadas e fallbacks).
    pub fn jit_stats(&self) -> JitStats {
        self.interp.jit_stats()
    }

    /// Objeto global (`globalThis`) deste contexto.
    pub fn global(&self) -> Value {
        self.interp.global_object()
    }

    /// Fixa um `Value` no conjunto de raízes do GC até o `RootGuard` cair.
    pub fn pin(&self, value: Value) -> RootGuard {
        self.interp.roots().pin(value)
    }

    /// Registra uma função nativa no objeto global.
    pub fn register_global_fn(
        &mut self,
        name: &str,
        length: u16,
        func: NativeFn,
    ) -> Result<Value, VmError> {
        let fn_val = self.interp.register_native(name, length, false, func)?;
        let guard = self.interp.roots().pin(fn_val);
        let global = self.interp.global_object();
        self.interp
            .set_property(global, &PropertyKey::from_utf8(name), fn_val)?;
        drop(guard);
        Ok(fn_val)
    }

    /// Define uma propriedade no objeto global.
    pub fn set_global(&mut self, name: &str, value: Value) -> Result<(), VmError> {
        let global = self.interp.global_object();
        self.interp
            .set_property(global, &PropertyKey::from_utf8(name), value)?;
        Ok(())
    }

    /// Lê uma propriedade do objeto global.
    pub fn get_global(&mut self, name: &str) -> Result<Value, VmError> {
        let global = self.interp.global_object();
        Ok(self
            .interp
            .get_property(global, &PropertyKey::from_utf8(name))?)
    }

    /// Chama uma função JavaScript ou nativa com `this` e argumentos.
    pub fn call(&mut self, callee: Value, this: Value, args: &[Value]) -> Result<Value, VmError> {
        Ok(self.interp.call(callee, this, args)?)
    }

    /// Compila um script sem executá-lo.
    pub fn compile_script(&self, source: &str) -> Result<Rc<FunctionInfo>, VmError> {
        compile_script(source).map_err(|e| VmError::Syntax(e.to_string()))
    }

    /// Compila um módulo ES sem executá-lo.
    pub fn compile_module(&self, source: &str) -> Result<Rc<FunctionInfo>, VmError> {
        compile_module(source).map_err(|e| VmError::Syntax(e.to_string()))
    }

    /// Transpila TypeScript/TSX para JavaScript.
    pub fn transpile_ts(
        &self,
        source: &str,
        is_module: bool,
        is_tsx: bool,
        path: &Path,
    ) -> Result<String, VmError> {
        let kind = if is_module {
            SourceKind::Module
        } else {
            SourceKind::Script
        };
        let lang = if is_tsx {
            Language::Tsx
        } else {
            Language::TypeScript
        };
        transpile(source, kind, lang, path)
            .map(|out| out.code)
            .map_err(|e| VmError::Syntax(e.to_string()))
    }

    /// Executa uma função compilada previamente.
    pub fn run_compiled(&mut self, function: Rc<FunctionInfo>) -> Result<Value, VmError> {
        Ok(self.interp.run(function)?)
    }

    /// Executa uma função compilada sem drenar microtasks (controlado pelo event loop).
    pub fn run_compiled_no_drain(&mut self, function: Rc<FunctionInfo>) -> Result<Value, VmError> {
        Ok(self.interp.run_no_drain(function)?)
    }

    /// Compila e executa um script clássico sem drenar microtasks.
    pub fn eval_script_no_drain(&mut self, source: &str) -> Result<Value, VmError> {
        let function = self.compile_script(source)?;
        self.run_compiled_no_drain(function)
    }

    /// Compila e avalia uma expressão JavaScript sem drenar microtasks.
    pub fn eval_expression_no_drain(&mut self, source: &str) -> Result<Value, VmError> {
        let function = compile_expression(source).map_err(|e| VmError::Syntax(e.to_string()))?;
        self.run_compiled_no_drain(function)
    }

    /// Compila e executa um script clássico.
    pub fn eval_script(&mut self, source: &str) -> Result<Value, VmError> {
        let function = self.compile_script(source)?;
        self.run_compiled(function)
    }

    /// Compila e avalia uma expressão JavaScript.
    pub fn eval_expression(&mut self, source: &str) -> Result<Value, VmError> {
        let function = compile_expression(source).map_err(|e| VmError::Syntax(e.to_string()))?;
        self.run_compiled(function)
    }

    /// Compila e executa um módulo ES, retornando o objeto de namespace/exports.
    pub fn eval_module(&mut self, source: &str) -> Result<Value, VmError> {
        let function = self.compile_module(source)?;
        self.run_compiled(function)
    }

    /// Drena a fila de microtasks (Promises).
    pub fn drain_microtasks(&mut self) -> Result<(), VmError> {
        Ok(self.interp.drain_microtasks()?)
    }

    /// Formata um `Value` como string legível (para REPL / `-p` / logs).
    pub fn format_value(&mut self, value: Value) -> Result<String, VmError> {
        if value.is_undefined() {
            return Ok("undefined".to_string());
        }
        if value.is_null() {
            return Ok("null".to_string());
        }
        if let Some(b) = value.as_bool() {
            return Ok(if b { "true" } else { "false" }.to_string());
        }
        let s = self.interp.to_string(value)?;
        let units = self.interp.string_units(s).unwrap_or_default();
        Ok(String::from_utf16_lossy(&units))
    }
}

/// Compila e executa um script no interpretador com a biblioteca padrão instalada.
pub fn run_script(source: &str) -> Result<(), String> {
    let mut ctx = VmContext::new().map_err(|e| e.to_string())?;
    ctx.eval_script(source)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Compila e avalia uma expressão JavaScript com a biblioteca padrão instalada.
pub fn eval_expression(source: &str) -> Result<Value, String> {
    let mut ctx = VmContext::new().map_err(|e| e.to_string())?;
    ctx.eval_expression(source).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::{Value, VmContext, VmError, eval_expression, run_script};

    #[test]
    fn vm_executes_stdlib_scripts() {
        let v = eval_expression("Math.imul(6, 7)").unwrap();
        assert_eq!(v.as_f64().unwrap(), 42.0);

        let v2 = eval_expression("JSON.parse('{\"x\": 123}').x").unwrap();
        assert_eq!(v2.as_f64().unwrap(), 123.0);

        let v3 = eval_expression("Number.isSafeInteger(42)").unwrap();
        assert_eq!(v3.as_bool(), Some(true));

        run_script(
            "let m = new Map(); m.set('k', 99); if (m.get('k') !== 99) throw new Error('map');",
        )
        .unwrap();
        run_script("let d = new Date('2026-12-25T00:00:00Z'); if (d.getUTCFullYear() !== 2026) throw new Error('date');").unwrap();
    }

    #[test]
    fn std05_map_set_symbol_iterator_and_iteration() {
        run_script(
            r#"
            const s = new Set();
            s.add(10);
            s.add(20);
            s.add(30);
            let sum = 0;
            for (const v of s) sum += v;
            if (sum !== 60) throw new Error("set for-of: " + sum);
            const spread = [...s];
            if (spread.length !== 3 || spread[1] !== 20) throw new Error("set spread");
            const it = s.values();
            if (it.next().value !== 10 || it.next().value !== 20) throw new Error("set values next");
            if (it.next().value !== 30 || it.next().done !== true) throw new Error("set done");
            const entries = [];
            for (const pair of s.entries()) entries.push(pair[0] + ":" + pair[1]);
            if (entries.join(",") !== "10:10,20:20,30:30") throw new Error("set entries");
            const m = new Map();
            m.set("a", 1);
            m.set("b", 2);
            let mv = "";
            for (const pair of m) mv += pair[0] + pair[1];
            if (mv !== "a1b2") throw new Error("map for-of: " + mv);
            const keys = [...m.keys()];
            if (keys.join(",") !== "a,b") throw new Error("map keys");
            const vals = [...m.values()];
            if (vals.join(",") !== "1,2") throw new Error("map values");
            if (typeof s[Symbol.iterator] !== "function") throw new Error("set symbol");
            if (s[Symbol.iterator]().next().value !== 10) throw new Error("set symbol call");
            "#,
        )
        .unwrap();
    }

    #[test]
    fn c3_bigint_literals_arithmetic_and_comparisons() {
        run_script(
            r#"
            let acc = 0n;
            for (let i = 1; i <= 100; i++) acc += BigInt(i);
            if (acc.toString() !== "5050") throw new Error("soma: " + acc);
            if (0n !== 0n || 1n === 1 || typeof 1n !== "bigint") throw new Error("literal/eq");
            if (!(1n == 1) || !(1n == "1") || !(1n == "0x1")) throw new Error("loose eq");
            if (5n / 2n !== 2n || -5n / 2n !== -2n) throw new Error("div");
            if (5n % 2n !== 1n || -5n % 2n !== -1n) throw new Error("mod");
            if (2n ** 10n !== 1024n) throw new Error("pow");
            if ((1n << 100n) !== 1267650600228229401496703205376n) throw new Error("shl");
            if ((1267650600228229401496703205376n >> 100n) !== 1n) throw new Error("shr");
            if ((5n & 3n) !== 1n || (5n | 2n) !== 7n || (5n ^ 1n) !== 4n) throw new Error("bit");
            if (-7n !== -7n || !(-1n < 0n)) throw new Error("unary");
            if (!(2n < 2.5) || (2n > 2.5) || !(3n > 2.5)) throw new Error("bigint-number cmp");
            let threw = false;
            try { 1n + 1; } catch (e) { threw = e instanceof TypeError; }
            if (!threw) throw new Error("mix deve falhar");
            threw = false;
            try { 1n / 0n; } catch (e) { threw = e instanceof RangeError; }
            if (!threw) throw new Error("div zero");
            "#,
        )
        .unwrap();
    }

    #[test]
    fn rt01_context_native_functions_and_errors() {
        let mut ctx = VmContext::new().unwrap();
        ctx.register_global_fn("addNative", 2, |host, _this, args| {
            let a = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let b = host.to_number(args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
            Ok(Value::from_f64(a + b))
        })
        .unwrap();

        let sum = ctx.eval_expression("addNative(19, 23)").unwrap();
        assert_eq!(sum.as_f64().unwrap(), 42.0);

        let ts_js = ctx
            .transpile_ts(
                "export const x: number = 7;",
                true,
                false,
                std::path::Path::new("a.ts"),
            )
            .unwrap();
        assert!(ts_js.contains("const x = 7"));

        let err = ctx
            .eval_script("throw new TypeError('falha');")
            .unwrap_err();
        assert!(matches!(err, VmError::Runtime(msg) if msg.contains("TypeError")));
    }

    #[test]
    fn function_constructor_returns_a_callable_function() {
        let mut ctx = VmContext::new().unwrap();
        let function = ctx
            .eval_expression("Function('value', 'return value + 1')")
            .unwrap();
        let result = ctx
            .call(function, Value::UNDEFINED, &[Value::from_i32(41)])
            .unwrap();
        assert_eq!(result.as_f64().unwrap(), 42.0);
    }

    #[test]
    fn opt11_lazy_builtins_and_heap_snapshot() {
        let mut ctx = VmContext::new_minimal();
        assert_eq!(
            ctx.eval_expression("10 + 32").unwrap().as_f64().unwrap(),
            42.0
        );

        let snap = super::HeapSnapshot {
            globals: vec![("bootVersion".to_string(), 26.0)],
            string_globals: vec![("bootMode".to_string(), "fast".to_string())],
        };
        let bytes = snap.to_bytes();
        let decoded = super::HeapSnapshot::from_bytes(&bytes).unwrap();
        ctx.restore_snapshot(&decoded).unwrap();
        assert_eq!(
            ctx.get_global("bootVersion").unwrap().as_f64().unwrap(),
            26.0
        );

        ctx.ensure_stdlib().unwrap();
        assert_eq!(
            ctx.eval_expression("Math.imul(6, 7)")
                .unwrap()
                .as_f64()
                .unwrap(),
            42.0
        );
    }

    #[test]
    fn jit_baseline_executes_integer_functions_with_interpreter_fallback() {
        let mut ctx = VmContext::new().unwrap();
        ctx.eval_script("const jitSoma = () => 20 + 22;").unwrap();
        let result = ctx.eval_expression("jitSoma()").unwrap();
        assert_eq!(result.as_f64().unwrap(), 42.0);
        let stats = ctx.jit_stats();
        assert!(stats.compiled >= 1);
        assert!(stats.executed >= 1);

        // Função com parâmetros/strings continua no interpretador com semântica JS.
        ctx.eval_script("function concat(a, b) { return a + b; }")
            .unwrap();
        let result = ctx.eval_expression("concat('x', 'y')").unwrap();
        assert_eq!(ctx.format_value(result).unwrap(), "xy");
    }

    #[test]
    fn jit_baseline_executes_recursive_load_name_calls() {
        let mut ctx = VmContext::new().unwrap();
        ctx.eval_script(
            "function fib(n) { if (n <= 1) return n; return fib(n - 1) + fib(n - 2); }",
        )
        .unwrap();
        let result = ctx.eval_expression("fib(20)").unwrap();
        assert_eq!(result.as_f64().unwrap(), 6_765.0);
        let stats = ctx.jit_stats();
        assert!(stats.compiled >= 1, "{stats:?}");
        assert!(stats.executed >= 1, "{stats:?}");
    }

    #[test]
    fn jit_osr_promotes_hot_loop_and_restores_frame_on_exit() {
        let mut ctx = VmContext::new().unwrap();
        ctx.eval_script(
            "function soma(n) { let s = 0; for (let i = 0; i < n; i++) { s = s + i; } return s; }",
        )
        .unwrap();
        let result = ctx.eval_expression("soma(2000)").unwrap();
        assert_eq!(result.as_f64().unwrap(), 1_999_000.0);
        let stats = ctx.jit_stats();
        assert!(stats.osr_compiled >= 1, "{stats:?}");
        assert!(stats.osr_executed >= 1, "{stats:?}");
    }

    #[test]
    fn jit_osr_deopt_restores_interpreter_state_on_overflow() {
        let mut ctx = VmContext::new().unwrap();
        ctx.eval_script(
            "function somaGrande(n) { let s = 0; for (let i = 0; i < n; i++) { s = s + i; } return s; }",
        )
        .unwrap();
        let result = ctx.eval_expression("somaGrande(70000)").unwrap();
        assert_eq!(result.as_f64().unwrap(), 2_449_965_000.0);
        let stats = ctx.jit_stats();
        assert!(stats.osr_compiled >= 1, "{stats:?}");
        assert!(stats.osr_executed >= 1, "{stats:?}");
        assert!(stats.fallbacks >= 1, "{stats:?}");
    }

    #[test]
    fn rel01_deterministic_compiler_and_interp_fuzzing() {
        let count = super::fuzz::fuzz_compiler_and_interp(40, 0xCAFE_BABE_1234_5678);
        assert_eq!(count, 40);
    }
}
