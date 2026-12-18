# atom_jit

## Função

Compilação JIT do ATOM com Cranelift: baseline com stack maps (OPT-05), on-stack replacement (OPT-07), desotimização (OPT-08), otimizador com especulação de tipos (OPT-09) e inlining/escape analysis (OPT-10).

## API

Ainda sem API pública; será definida na OPT-05.

## Invariantes

- Memória de código é W^X; nunca simultaneamente gravável e executável.
- Segue a convenção de chamada e o unwind do Windows x64.
- Frames gerados pelo JIT são compatíveis com os frames do interpretador e com desotimização.
- Fallback para o interpretador quando a compilação falha.
- `unsafe` é permitido aqui, sempre acompanhado de `// SAFETY:`.
