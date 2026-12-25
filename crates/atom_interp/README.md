# atom_interp

## Função

Interpretador de bytecode do ATOM (BC-02 em diante): loop iterativo com pilha
própria de frames, execução das instruções de bytecode e raízes de GC por
frame. A BC-02 cobre o formato de registradores + acumulador, saltos, retorno
e operações primitivas; literais de string, objetos, escopos, funções,
exceções e chamadas entram nas tarefas BC-03 a BC-12.

## API

- `Interpreter`: `new()`, `with_stack_limit(frame_limit)`,
  `with_roots(RootSet, frame_limit)`, `run(Rc<FunctionInfo>) -> Result<Value, RuntimeError>`,
  `roots()`, `stack()`, `stack_mut()`.
- `VmStack`: `new`, `with_limits(roots, frame_limit, slot_limit)`, `push(function, caller)`,
  `pop`, `clear`, `top`/`top_mut`, `frames`, `depth`, `is_empty`, `used_slots`,
  `limit`, `slot_limit` e `roots`.
- `Frame`: `function`, `kind`, `pc`/`set_pc`, `caller`, `accumulator`/`set_accumulator`,
  `register`/`set_register`, `slot_count`. O slot `0` é o acumulador e `1..` são
  os registradores; todos começam como `undefined` e são `RootArray` do GC.
- `FrameKind`: `Interpreter`, `BaselineJit`, `OptimizedJit`, `NativeBuiltin`.
- `RuntimeError`: `StackOverflow`, `InvalidBytecode`, `InvalidRegister`,
  `UnsupportedOpcode`, `UnsupportedInstruction`, `UnsupportedConstant`,
  `InvalidConstant`, `NotNumeric`, `MissingFrame`, `StackNotEmpty`.
- Limites padrão: `DEFAULT_STACK_LIMIT` (1024 frames) e `DEFAULT_SLOT_LIMIT`
  (1 MiB de slots, contando acumulador e registradores).

## Execução na BC-02

- `run` verifica o bytecode com `atom_bytecode::verify` antes de empilhar o
  frame raiz. Um erro de execução desempilha todos os frames.
- Instruções suportadas: `LoadUndefined`, `LoadNull`, `LoadTrue`, `LoadFalse`,
  `LoadConst` (números), `LoadReg`, `StoreReg`, operações binárias
  aritméticas/bitwise/comparação/igualdade, unárias (`Neg`, `Pos`, `Not`,
  `BitNot`, `Void`, `Inc`, `Dec`, `ToNumber`), saltos incondicionais e
  condicionais (`Jump`, `JumpIfFalse`, `JumpIfTrue`, `JumpIfNullish`,
  `JumpIfNotUndefined`) e `Return`.
- `LoadConst` de string retorna `UnsupportedConstant` por enquanto; o restante
  do conjunto de opcodes retorna `UnsupportedInstruction`.
- `===` compara números por valor (`NaN !== NaN`, `+0 === -0`) e imediatos por
  bits; `==` cobre null/undefined e coerção numérica de booleanos e números.

## Invariantes

- O loop do interpretador nunca usa recursão do Rust para executar JavaScript.
- Recursão infinita de JavaScript vira `RuntimeError::StackOverflow`, sem
  derrubar o processo.
- Nenhum `Value` fica em variável Rust através de uma operação que aloque;
  os slots vivos dos frames são registrados no `RootSet`.
- Não importa `atom_builtins`: a comunicação acontece por traits definidas em
  `atom_objects`.
- Revalida objetos e buffers após qualquer chamada que execute JS.
- `unsafe` não é permitido neste crate.
