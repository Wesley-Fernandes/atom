use crate::{VmContext, VmError};

/// Executa fuzzing determinístico no compilador e interpretador garantindo
/// ausência de panic ou estouro de pilha (REL-01).
pub fn fuzz_compiler_and_interp(iterations: usize, seed_init: u64) -> usize {
    let mut seed = seed_init;
    let fragments = [
        "let x = 1 + 2;",
        "function f(n){ if(n<=0) return 0; return f(n-1); } f(5);",
        "try { throw new Error('e'); } catch (e) { e.message; }",
        "({ a: [1, 2, 3] }).a.length;",
        "class A { m() { return 7; } } new A().m();",
        "(((invalid syntax",
        "let a = ;",
        "function rec(){ return rec(); } rec();",
        "new Map().set('k', 1);",
        "JSON.parse('{bad');",
    ];
    let mut executed = 0usize;
    for _ in 0..iterations {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let idx = (seed >> 32) as usize % fragments.len();
        let src = fragments[idx];
        let mut ctx = VmContext::new_minimal();
        let _res: Result<_, VmError> = ctx.eval_script(src);
        executed += 1;
    }
    executed
}
