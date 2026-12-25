# atom_interp

## Função

Interpretador de bytecode do ATOM (BC-02 em diante): loop iterativo com pilha
própria de frames, execução das instruções de bytecode e raízes de GC por
frame. A BC-03 adiciona literais de string no heap e os operadores e coerções
de primitivos com semântica ECMAScript; objetos, escopos, funções, exceções e
chamadas entram nas tarefas BC-04 a BC-12.

## API

- `Interpreter`: `new()`, `with_stack_limit(frame_limit)`,
  `with_roots(RootSet, frame_limit)`, `run(Rc<FunctionInfo>) -> Result<Value, RuntimeError>`,
  `roots()`, `heap()`, `heap_mut()`, `stack()`, `stack_mut()`.
- `VmStack`: `new`, `with_limits(roots, frame_limit, slot_limit)`, `push(function, caller)`,
  `pop`, `clear`, `top`/`top_mut`, `frames`, `depth`, `is_empty`, `used_slots`,
  `limit`, `slot_limit` e `roots`.
- `Frame`: `function`, `kind`, `pc`/`set_pc`, `caller`, `accumulator`/`set_accumulator`,
  `register`/`set_register`, `slot_count`. O slot `0` é o acumulador e `1..` são
  os registradores; todos começam como `undefined` e são `RootArray` do GC.
- `FrameKind`: `Interpreter`, `BaselineJit`, `OptimizedJit`, `NativeBuiltin`.
- `RuntimeError`: `StackOverflow`, `InvalidBytecode`, `InvalidRegister`,
  `UnsupportedOpcode`, `UnsupportedInstruction`, `InvalidConstant`,
  `TypeError`, `OutOfMemory`, `Object`, `MissingFrame`, `StackNotEmpty`.
- Limites padrão: `DEFAULT_STACK_LIMIT` (1024 frames) e `DEFAULT_SLOT_LIMIT`
  (1 MiB de slots, contando acumulador e registradores).

## Execução na BC-03

- `run` verifica o bytecode com `atom_bytecode::verify` antes de empilhar o
  frame raiz. Um erro de execução desempilha todos os frames.
- Instruções suportadas: `LoadUndefined`, `LoadNull`, `LoadTrue`, `LoadFalse`,
  `LoadConst` (números e strings internadas no `JsHeap`), `LoadReg`,
  `StoreReg`, operações binárias aritméticas/bitwise/comparação/igualdade,
  unárias (`Neg`, `Pos`, `Not`, `BitNot`, `Typeof`, `Void`, `Inc`, `Dec`,
  `ToNumber`, `ToString`, `ToPropertyKey`), saltos incondicionais e
  condicionais (`Jump`, `JumpIfFalse`, `JumpIfTrue`, `JumpIfNullish`,
  `JumpIfNotUndefined`) e `Return`.
- Coerções: `ToBoolean`, `ToNumber` (`StringNumericLiteral` com espaços,
  `Infinity`, prefixos bin/oct/hex e decimal), `ToString` (`Number::toString`),
  `ToPrimitive` de primitivos e `ToPropertyKey`. Objetos e arrays usam
  caminhos provisórios (`[object Object]` e `join(",")`) até as BC-05/BC-07.
- `===`/`!==` comparam números por valor, strings por conteúdo e células por
  identidade; `==`/`!=` cobrem as coerções entre primitivos. `**` segue
  `Number::exponentiate`.
- O restante do conjunto de opcodes (escopos, objetos, chamadas, `Throw`)
  retorna `UnsupportedInstruction`.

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
