# ATOM v2 — modelo de dados e coleta de lixo (T2.1)

Status: rascunho para revisão. **Não seguir para T2.2 sem aprovação.**

Este documento descreve o modelo de dados alvo da Fase 2. O interpretador
atual continua funcionando durante a migração; cada seção indica como o código
de hoje se liga ao modelo novo.

## 1. Valor (`Value`, 64 bits)

Continua o NaN-boxing da ADR 0001. Nada muda na codificação externa:

- Fora da região de tags, os bits são um `f64` IEEE-754 canônico (NaN vira
  `0x7FF8_0000_0000_0000`, `-0.0` é preservado).
- Região de tags: bits 63..51 todos `1`, bits 50..48 são a tag, bits 47..32
  são zero, bits 31..0 são o payload.

| Tag | Significado | Payload |
|---:|---|---|
| 0 | `undefined` | 0 |
| 1 | `null` | 0 |
| 2 / 3 | `false` / `true` | 0 |
| 4 | `empty` (buraco de array) | 0 |
| 5 | `int32` | bits do `i32` |
| 6 | **referência** | ponteiro ou deslocamento (ver §2) |
| 7 | reservada | — |

A mudança da Fase 2 é só o conteúdo da tag 6: em vez de `CellId` (índice no
`Vec`), o payload passa a ser um endereço de objeto na nova área gerenciada.

Requisito de conservação: `Value::as_cell` e `Value::from_cell` continuam
existindo como camada fina sobre a API de heap (§5), para não quebrar
`atom_builtins`, `atom_node` e `atom_napi` durante a migração.

## 2. Referência de heap

Duas opções foram consideradas:

- **A — endereço real de 32 bits** (payload é o deslocamento em uma arena de
  até 4 GiB). Leitura de campo é um `add`/`load`. Precisa de GC que move ou
  que não move; se mover, todo ponteiro precisa ser atualizado (raízes
  precisas, §4).
- **B — handle indexado** (payload é um índice `u32` em uma tabela de
  ponteiros). Estável com GC que move, mas cada acesso vira duas indireções.

**Escolha: A**, com o heap em uma arena alocada por `VirtualAlloc`/`mmap`
reservando 4 GiB de espaço virtual e comprometendo páginas sob demanda. O
payload de 32 bits é `endereco - base` (deslocamento). Isso mantém o `Value`
em 8 bytes, permite comparar referências por igualdade de bits e dá acesso
direto ao objeto. A coleta geracional (§4) copia objetos entre espaços da
arena e reescreve os deslocamentos.

Enquanto a coleta móvel não existir (T2.2 a T2.9), o endereço de um objeto
é estável; a T2.10 (raízes precisas) e a T2.13 (coleta geracional) trazem a
atualização de ponteiros.

## 3. Cabeçalho e layout das células

Toda célula começa com um cabeçalho de 8 bytes (alinhamento 8):

```
offset 0: u32  shape_or_tag   // id da shape (objetos/arrays) ou tipo (strings etc.)
offset 4: u8   kind           // String, Symbol, BigInt, Object, Array, Function, Environment, Host
          u8   flags          // 0x01 old, 0x02 remembered, 0x04 forwarding
          u16  size_or_hash   // tamanho em words (<= 64 KiB) ou hash da string
```

Células grandes (maior que o limite de promoção, ex.: 1 KiB) vão direto
para a geração antiga e usam um cabeçalho estendido com o tamanho em `u32`.

Layouts (todos alinhados a 8 bytes):

- **Objeto** (T2.3): cabeçalho, `shape: u32`, `slots_inline: [Value; 4]`,
  `slots_external: *mut Value` + `len: u32` (quando passa de 4).
  Muitas remoções (`> 8` numa janela) mudam `flags` para modo dicionário:
  `table: *mut DictEntry` em vez de shape.
- **Função** (T2.5): cabeçalho, `shape: u32` (propriedades comuns),
  `code: *const u8`, `env: Value`, `this_mode: u8`, `native_id: u32`,
  `home: Value`. Chamar lê campos diretos, sem busca de propriedade.
- **Array** (T2.7): cabeçalho, `shape: u32` (propriedades nomeadas),
  `length: u32`, `kind: u8` (int32 / double / generic), `elements: *mut T`.
- **String** (T2.8): cabeçalho, `hash: u32`, `len: u32`, `flags` (Latin-1 ou
  UTF-16), e para rope `left/right: Value`.
- **Environment**: cabeçalho, `parent: Value`, `len: u32`, `slots: [Value]`.
- **Buffer/ArrayBuffer** (T2.9): bloco de bytes com contagem de referências,
  `offset: u32`, `len: u32`; `slice`/`subarray` compartilham o bloco.

## 4. Como o GC acha as referências

Três fontes:

1. **Raízes** — `RootSet` (`atom_gc/src/roots.rs`) passa a guardar
   endereços de slot (`*mut Value`), não cópias. Assim a coleta móvel
   reescreve o slot diretamente. `RootGuard`, `HandleScope`, `SlotArray` e os
   frames de `VmStack` já são donos de buffers estáveis; a T2.10 troca o
   snapshot `values()` por uma lista de slots mutáveis e converte `Value`
   solto em `Handle<'scope>`.
2. **Descrição por célula** — o `kind` no cabeçalho escolhe um descritor que
   sabe quais words da célula são referências (mapa de bits para os slots
   inline e externos; `Value` para campos fixos de função/ambiente; pares
   chave/valor para Map/Set/WeakMap). Strings Latin-1/UTF-16 e BigInt não têm
   referências; ropes têm duas.
3. **Frames nativos do JIT** — `stack_maps` atuais indicam quais slots são
   `Value`. A partir da T2.10 o JIT antigo é desligado antes de qualquer
   coleta que mova objetos; quando o JIT voltar (Fase 4) ele reconstrói o
   frame a partir do mesmo descritor de valores.

Referências fracas (`WeakMap`, `WeakRef`, `FinalizationRegistry`) seguem o
algoritmo atual de ephemerons: marcar, propagar pares cuja chave ficou viva,
e limpar/somear após a marcação.

Gerações: espaço jovem (nursery, ponteiro de alocação, coleta por cópia) e
espaço velho (mark-sweep-copy). Barreira de escrita única na função
`write_ref(slot, value)` (já existente em `atom_gc::cell`): se o dono é
velho e o valor aponta para jovem, o dono entra no remembered set.

## 5. API única de heap e migração de `CellId`

Regra: nenhum código fora de `atom_gc`/`atom_objects` conhece o layout.
`atom_objects` expõe uma API estável por cima de um `Heap` novo:

```rust
pub trait HeapApi {
    fn alloc(&mut self, cell: CelulaNova) -> Result<Value, GcError>;
    fn get(&self, value: Value) -> Option<&HeapCell>;
    fn get_mut(&mut self, value: Value) -> Option<&mut HeapCell>;
    fn write_field(&mut self, holder: Value, slot: &mut Value, novo: Value);
    fn is_alive(&self, value: Value) -> bool;
}
```

### Fases da migração (ordem do plano)

1. **T2.2** — `PropertyKey` vira `KeyId(u32)` com um interner global por
   runtime (`key.rs`, `interner.rs`). Mantém tabela `KeyId -> UTF-16` e
   `KeyId -> SymbolId`; índice de array (`array_index`) não é internado.
   `ShapeTable` e ICs comparam `KeyId`.
2. **T2.3/T2.4** — objeto com slots inline + externos e modo dicionário;
   `ObjectData::values()` deixa de ser `Vec<Value>` e passa a ser
   `object_get_slot`/`object_set_slot` sobre endereço direto.
3. **T2.5/T2.6** — função e propriedades sob demanda dentro de
   `atom_interp`.
4. **T2.7/T2.8/T2.9** — arrays densos, ropes/Latin-1 e Buffer compartilhado
   passam a usar os mesmos layouts; parte do código atual (shapes, arrays,
   strings) já está próxima do alvo e será adaptada, não reescrita.
5. **T2.10 em diante** — raízes precisas, write barrier, nursery e coleta
   geracional. Antes da T2.12, desligar o JIT antigo (`ATOM_NO_JIT`
   forçado ou remoção do caminho de compilação) porque o código nativo guarda
   referências de 32 bits que a coleta móvel invalidaria.

### Camada de compatibilidade

Enquanto a migração não termina, `CellId` continua existindo como
`struct CellId(u32)` usado por `atom_builtins`, `atom_node`, `atom_napi` e
testes. `CellId` deixa de ser índice do `Vec` e passa a ser o deslocamento
bruto do objeto (ou um handle que resolve para o endereço). Funções como
`heap.get(cell)` e `Value::as_cell()` chamam a nova API, de modo que cada
crate pode ser convertido em commits pequenos, um por vez.

## 6. Critérios de aceite do modelo

- `Value` continua com 8 bytes; nenhuma conversão muda semântica de número
  (`-0`, `NaN`, `int32`) nem de referências.
- Leitura de campo de objeto é uma comparação de shape e uma carga, sem
  `match` em `Vec<Option<Cell>>`.
- Toda referência é visível pelo descritor da célula; o modo de teste
  "mover tudo a cada alocação" (T2.10) deve passar.
- `ATOM_GC_STRESS=1` continua passando em toda a suíte.
