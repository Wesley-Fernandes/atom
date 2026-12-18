# atom_bytecode

## Função

Formato de bytecode do ATOM (BC-01): instruções com registradores e acumulador, slots de feedback para inline caches (OPT-02), chunks de função e disassembler.

## API

Ainda sem API pública; será definida na BC-01.

## Invariantes

- O formato do bytecode é documentado antes de ser usado pelo compilador e pelo interpretador.
- Instruções usam registradores e acumulador, com slots de feedback reservados.
- O disassembler é capaz de mostrar qualquer instrução emitida.
- `unsafe` não é permitido neste crate.
