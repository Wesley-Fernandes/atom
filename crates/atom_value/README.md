# atom_value

## Função

Representação de valores JavaScript do ATOM. Implementa `Value` de 64 bits com NaN-boxing (MEM-01), cobrindo `undefined`, `null` booleanos, números (`int32` e double), o buraco `empty` de arrays e referências `CellId` para células do heap (strings, símbolos, BigInts e objetos nas tarefas seguintes).

## Layout de bits

- Fora da região de tags, os 64 bits são um `f64` IEEE-754. O único NaN numérico é o NaN quieto canônico positivo `0x7FF8_0000_0000_0000`.
- A região de tags é o NaN quieto negativo: bits 63..51 todos 1 (`0xFFF8_0000_0000_0000`). A tag ocupa os bits 50..48, os bits 47..32 são zero e o payload ocupa os bits 31..0.
- Tags: `0` = `undefined`, `1` = `null`, `2` = `false`, `3` = `true`, `4` = `empty`, `5` = `int32`, `6` = `CellId`; `7` é reservada.
- `[-2^31, 2^31-1]` inteiros exatos viram `int32`; `-0.0` permanece double para preservar o sinal; fora do intervalo viram double.

## API

- `Value` (`#[repr(transparent)]`, `Copy`, `Eq`/`Hash` por bits canônicos): constantes `UNDEFINED`, `NULL`, `TRUE`, `FALSE`, `EMPTY`; construtores `undefined`, `null`, `empty`, `from_bool`, `from_i32`, `from_f64`, `from_cell` e `from_bits(u64) -> Result<Value, ValueError>`; `to_bits() -> u64`.
- Classificação e leitura: `kind() -> ValueKind`, predicados `is_undefined`, `is_null`, `is_boolean`, `is_empty`, `is_int32`, `is_double`, `is_number`, `is_cell`, e acessores `as_bool`, `as_int32`, `as_cell`, `as_f64() -> Result<f64, ValueError>`.
- `CellId`: índice não zero de célula (`new(u32) -> Option<CellId>`, `get() -> u32`). O zero é reservado para "sem célula".
- `ValueError`: `NotANumber`, `InvalidTag(u8)`, `ReservedBitsSet` e `InvalidPayload`.

## Invariantes

- Todo `Value` mantido durante uma alocação precisa estar em um handle do `atom_gc`.
- Todo valor é canônico: tags usam apenas tags conhecidas, bits reservados são zero e payloads de imediatos/células são válidos. `from_bits` rejeita padrões malformados em vez de criar um valor inválido.
- `as_f64` aceita doubles e converte `int32`; valores não numéricos e padrões reservados retornam erro, nunca um NaN silencioso.
- Strings JavaScript são UTF-16; este crate não converte para `String` do Rust dentro do motor.
- `unsafe` é permitido aqui, sempre acompanhado de `// SAFETY:`; a implementação atual não precisa de `unsafe`.
- Entrada inválida nunca pode causar panic: `from_bits` e `as_f64` retornam erro.
- Testes de propriedade usam SplitMix64 determinístico (sem dependências externas) e reduzem iterações sob Miri (`cfg!(miri)`).
