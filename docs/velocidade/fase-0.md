# Fase 0 — resultados

Data: 2026-12-27
Escopo: itens P0 do estudo `docs/velocidade/estudo-v8.md` — corrigir os dois timeouts
(`map.ts` e `typedarray.ts`) com estruturas de dados/fast paths, sem JIT.

## O que foi entregue

### 1. `Map`/`Set` com tabela hash em ordem de inserção

Antes: `MapData` e `SetData` usavam `Vec` com busca linear (`position`/`any`), custo
O(n) por `set`/`get`/`has`/`delete`. Em `map.ts` (100 000 chaves, 6M operações), isso
gerava ~200 bilhões de comparações e estourava o timeout.

Agora (`crates/atom_builtins/src/std05_collections.rs`):
- `OrderedHashTable<V>` com buckets (potência de 2), encadeamento por `chain` e
  entradas em ordem de inserção; hash de `Value` com `SameValueZero` em `find_index`
  (números `-0`/NaN normalizados, strings por conteúdo, células por identidade).
- `MapData` usa `OrderedHashTable<Value>`; `SetData` usa `OrderedHashTable<()>`.
- Inserção O(1) amortizada com rehash quando a carga dobra; remoção desliga da cadeia
  e marca buraco; compactação quando há muitos buracos.
- `trace` do GC marca chaves/valores das entradas vivas; `iterable_snapshot` continua
  devolvendo a ordem de inserção; `forEach` e iteradores (`keys`/`values`/`entries`)
  usam os snapshots da tabela.
- `std05_iter.rs` atualizado para a nova API (`entries_vec`/`keys_vec`/`values_vec`).

### 2. Acesso indexado direto em `TypedArray`

Antes: `TypedArrayData` só tinha métodos; `arr[i]` caía no caminho comum de
propriedades e gravava uma propriedade `"i"` no objeto de backing (`object_set`), com
uma shape nova (clonando listas) por índice. Em `typedarray.ts` (10M escritas + 10M
leituras), isso estourava o timeout e consumia memória com 10M de propriedades.

Agora:
- `crates/atom_objects/src/host.rs`: `BuiltinPayload` ganhou um protocolo opcional de
  índice inteiro: `supports_indexed`, `indexed_get`, `indexed_write` e `write_bytes_at`.
  A escrita é em duas fases (`IndexedWrite`: buffer, offset, bytes, len) para evitar
  empréstimo duplo do heap.
- `crates/atom_builtins/src/std09_buffers.rs`:
  - `TypedArrayData` lê/escreve direto nos bytes de `ArrayBufferData`, com checagem
    de faixa e limite; índice fora da faixa lê `undefined` e ignora escrita.
  - `ArrayBufferData::write_bytes_at` grava no buffer e rejeita buffer destacado
    (detached).
  - Conversões de inteiros agora seguem o wrap do JS (módulo 2^N): `Uint32(-1)` vira
    `4294967295`, `Int8(130)` vira `-126`, `Int16(40000)` vira `-25536`,
    `Uint8Clamped` continua com clamp; `Float32`/`Float64` preservam `-0`.
- `crates/atom_interp/src/object.rs`: `builtin_indexed_get`/`builtin_indexed_set` e
  ganchos em `get_property`/`set_property` antes do caminho comum (chaves de índice
  canônicas).
- `crates/atom_interp/src/vm_objects.rs`: `GetElem`/`SetElem` com chave `int32` chamam
  o acesso indexado direto sem criar `PropertyKey`.
- `crates/atom_interp/src/host_impl.rs`: `get_property`/`set_property` do host também
  consultam o acesso indexado antes do backing (para builtins que leem/gravam índices).

## Resultados

Comandos usados:
`node bench.mjs --only atom --bench <arquivo.ts> --timeout 60000` (um par por vez),
e `node --jitless` como referência (Node v26.15.0).

| Teste | Atom antes | Atom depois | Node `--jitless` | Ganho antes→depois |
|---|---:|---:|---:|---:|
| `map.ts` | timeout (>120 s) | **11,2 s** | 407 ms | passou a rodar |
| `typedarray.ts` | timeout (>120 s) | **14,2 s** | 548 ms | passou a rodar |

Os números atuais ainda ficam em ~27× (`map.ts`) e ~26× (`typedarray.ts`) o Node
`--jitless`. O que resta é o custo por chamada de builtin/propriedade e o laço do
interpretador — itens das fases 1 e 2 do estudo, não da Fase 0.

### Validação de resultado (checksum)

`target/release/atom.exe tests/speed/map.ts` e `typedarray.ts` contra `node`:

- `map.ts`: `Checksum: 3899999499500` em ambos.
- `typedarray.ts`: `Soma: 149999985000000` em ambos.

### Testes automatizados

- `cargo test -p atom_builtins`: 11/11 ok (inclui `std05_collections...` e
  `std09_buffers_typed_arrays_dataview_atomics`).
- `cargo test -p atom_interp`: 31/31 unittests + 7/7 `expressions` ok;
  `atom_vm` 9/9 ok.
- Verificação manual com `atom.exe -e` cobrindo: `Map` com chaves string/NaN/-0/int,
  `delete`, ordem de `keys`; `Set` com repetição, `delete`, spread;
  `TypedArray` com `Uint32Array` (valores negativos, fracionários e fora da faixa),
  `Int8Array`, `Int16Array`, `Uint8ClampedArray`, `Float64Array` (`-0`), `.set` e cópia
  entre TypedArrays.

## Observações e pendências

- `Map.prototype.size` e `Set.prototype.size` continuam sendo funções no protótipo
  (comportamento anterior, visto em `-e` como `[Function: size]`), não getters. Fora
  do escopo da Fase 0; vale corrigir em compatibilidade.
- `own_keys`/`has_own_property` de `TypedArray` ainda não refletem os índices
  (o acesso direto cobre leitura/escrita e builtins que usam `get_property`/
  `set_property`). `Object.keys(ta)`, `in` e `for...in` indexado ficam para depois.
- Escrita em `TypedArray` destacado (`detached`) propaga `TypeError` (mesma política de
  `write_ta_elem`/DataView); leitura devolve `undefined`.
- `metrics.json` é sobrescrito a cada execução do `bench.mjs`; o último run deixou
  apenas `node` com `map.ts`/`typedarray.ts`. Os números completos estão nas tabelas
  desta pasta e no doc de análise.
- Próximo passo sugerido: Fase 1 (chaves/`length` estáticas, `KeyId`, fast path de
  array/`GetElem` para `Array`) para atacar `array.ts` e `spread.ts`.
