# atom_bytecode

## Função

Formato de bytecode do ATOM (BC-01): instruções em registradores + acumulador,
slots de feedback para inline caches (OPT-02), chunks de função imutáveis e
disassembler.

## Formato

- Uma função (`FunctionInfo`) é `code` (bytes), pool de constantes, funções
  aninhadas, número de registradores/parâmetros/slots de feedback, tabela de
  exceções e posições de origem. O bytecode e as tabelas laterais são
  imutáveis após a compilação; o vetor de feedback vive fora do código.
- Cada instrução é `opcode: u8` seguido de operandos fixos em little-endian,
  na ordem de `operands(op)`. Larguras: `Reg`, `Slot` e `U16` = 2 bytes;
  `Index` e `Jump` = 4 bytes. `Jump` é deslocamento absoluto em bytes.
- O acumulador é implícito: a maioria das operações lê o acumulador e/ou um
  registrador e escreve o resultado no acumulador (`LoadReg`/`StoreReg` o
  movem para/de registradores `u16`).
- `Index` referencia constantes UTF-16/números, nomes (sempre constantes de
  string), funções aninhadas (`CreateClosure`) ou contagens. `Slot` referencia
  um slot de feedback da instância da função.
- `ExceptionEntry` cobre `[start, end)` e salta para `handler` restaurando o
  ambiente até `env_depth`; `SourcePosition` mapeia `pc` para linha/coluna
  1-based.
- `verify` rejeita opcode inválido, operando fora da faixa, índice de pool ou
  função inválido, salto para meio de instrução, feedback inexistente e
  entrada de exceção inconsistente (inclusive nas funções aninhadas).

## API

- `Op`, `OperandKind`, `operands(op)`, `instruction_len(op)`.
- `BytecodeBuilder`: `emit`, `emit_jump`/`patch_jump`, `alloc_reg`/`free_reg`
  (`alloc_regs`/`free_regs`), `alloc_feedback`, `add_constant`,
  `string_constant`, `units_constant`, `number_constant`, `add_function`,
  `mark`, `here`, `finish`.
- `Constant`, `FunctionInfo`, `ExceptionEntry`, `SourcePosition`, `escape_utf16`.
- `disassemble(&FunctionInfo) -> String` (formato textual estável, com
  anotações de constantes, nomes, funções e exceções) e `verify`.
- `decode_instruction`, `read_u16`, `read_u32`.

## Invariantes

- O bytecode não guarda `Value` nem ponteiro: constantes são imaterializadas
  (`Number(f64)`/`String(Vec<u16>)`).
- Slots de feedback são separados do código e reservados pelo compilador.
- O disassembler mostra qualquer instrução emitida e o `verify` garante que o
  código gerado é executável.
- `unsafe` não é permitido neste crate.
