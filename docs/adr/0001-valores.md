# ADR 0001 — Valores de 64 bits com NaN-boxing e referências por célula

- Status: aceita
- Data: 2026-12-17
- Tarefas relacionadas: MEM-01, MEM-02, MEM-03, MEM-07

## Contexto

O motor precisa de um `Value` barato de copiar, que represente números IEEE-754,
booleanos, `undefined`, `null`, o buraco de array, símbolos, strings, BigInts e
objetos. O roadmap exige NaN-boxing (MEM-01) e handles que preparem o GC para
mover células (MEM-03). As regras do projeto proíbem ponteiro cru fora de
`atom_value`, `atom_gc`, `atom_objects`, `atom_jit` e `atom_napi`, e exigem que
todo `Value` mantido durante uma alocação esteja em um handle.

## Decisão

1. **Um único `u64`.** `Value` é um `#[repr(transparent)] struct Value(u64)`,
   `Copy`, sem ponteiro e sem lifetime. O tamanho é verificado em teste estático
   (`size_of::<Value>() == 8`).
2. **Doubles.** Todo bit pattern que não seja NaN reservado é um `f64` IEEE-754.
   O único NaN produzido pelo motor para um número é o NaN quieto canônico
   positivo (`0x7FF8_0000_0000_0000`). Qualquer NaN de entrada é canonicalizado
   antes de virar `Value`.
3. **Espaço de tags.** A região de NaNs quietos negativos (sinal 1, expoente
   todo 1, bit quieto 1) é reservada para tags. Os bits livres carregam uma tag
   de 3 bits e um payload de 32 bits; bits restantes são zero e verificados em
   teste. Nenhum double legítimo do motor cai nessa região.
4. **Imediatos.** `undefined`, `null`, `true`, `false`, `empty` (buraco) e
   `int32` são imediatos. Inteiros em `[-2^31, 2^31-1]` não alocam; fora disso
   viram double, como na especificação.
5. **Heap por célula.** Strings, símbolos, BigInts e objetos vivem em células do
   heap. Um `Value` de heap guarda um `CellId(u32)` (índice estável na tabela de
   células), nunca o endereço da célula. O zero é reservado para "sem célula".
   Assim um GC que move células só atualiza a tabela de endereços do heap; todos
   os `Value` existentes continuam válidos, sem varredura de ponteiros.
6. **Handles.** Um handle é um slot em `RootSet`/`HandleScope` que contém um
   `Value`. A API de alocação só aceita handles para valores que precisam
   sobreviver a uma alocação; o tipo `Value` "solto" existe para trânsito curto
   e para slots de frame já descritos ao GC. `Handle<'scope>` não escapa do
   escopo.
7. **Strings.** Strings JS são sequências UTF-16 (Latin-1 é uma otimização
   interna futura). O motor não converte para `String` do Rust; formatação para
   diagnóstico acontece só nas bordas (CLI, mensagens de erro, testes).

## Invariantes

- `Value` é sempre criado/inspecionado pelas funções de `atom_value`; `unsafe`
  fica confinado a esse crate e cada bloco tem `// SAFETY:`.
- Nenhum `Value` pode atravessar uma alocação fora de um handle ou de um slot
  descrito em frame/objeto.
- `CellId` só é válido enquanto a célula estiver viva; o GC mantém a tabela e
  os slots de objeto atualizados.
- Conversões para `f64` só aceitam bits fora do espaço de tags; qualquer padrão
  reservado desconhecido é erro interno, não `NaN` silencioso.

## Consequências

- Valores são `Copy` e baratos; não há contagem de referências nem `Rc` no
  caminho quente.
- Ler um objeto exige uma indireção adicional (`CellId` → tabela → célula).
  É o preço da segurança de movimento; será medido com os benchmarks (OPT-01).
- Bits de NaN observáveis via `DataView`/`Float64Array` não passam por `Value`
  quando armazenados em buffers binários; os testes de MEM-07 comparam com o
  Node. Se a especificação exigir preservar payload de NaN em algum caminho,
  esse caminho usará um `f64` separado do espaço de tags.
- Immediates de `int32` e doubles sem alocação reduzem pressão no GC em laços
  numéricos.

## Alternativas descartadas

- **Ponteiro cru dentro de `Value`:** mais rápido, mas exige pinning/forwarding
  e dificulta mover GC sem patching de todos os slots.
- **Struct { tag, payload } de 16 bytes:** simples, porém dobra o tamanho de
  arrays e slots de frame e perde a vantagem de NaN-boxing.
- **Tudo em célula (sem I/O imediatos):** mais uniforme, mas aloca em laços
  aritméticos comuns.

## Revisão

Revisado contra `docs/AGENTS.MD`: sem ponteiro cru fora dos crates permitidos,
todo valor que cruza alocação tem handle, strings permanecem UTF-16 dentro do
motor e a semântica numérica será conferida contra o Node em MEM-01/MEM-07.

### Implementação na MEM-01

- Layout concreto: a região de tags é `0xFFF8_0000_0000_0000` (bits 63..51 em
  `1`); a tag de 3 bits ocupa os bits 50..48, os bits 47..32 são zero e o
  payload ocupa os bits 31..0. Tags: `0` `undefined`, `1` `null`, `2` `false`,
  `3` `true`, `4` `empty`, `5` `int32`, `6` `CellId`, `7` reservada.
- `Value::from_f64` canonicaliza qualquer NaN para o NaN quieto positivo
  `0x7FF8_0000_0000_0000`, preserva `-0.0` como double e normaliza inteiros
  exatos em `[-2^31, 2^31-1]` para `int32`. `Value::from_bits` valida tags,
  bits reservados e payloads; `as_f64` converte `int32` e doubles e retorna
  erro para não números e padrões reservados, nunca um NaN silencioso.
- `CellId` é um `NonZeroU32` em `#[repr(transparent)]`; o zero nunca é um
  `CellId` válido.
- O crate não usa `unsafe`; os testes de propriedade usam SplitMix64
  determinístico (sem dependência externa) e reduzem iterações sob Miri.
