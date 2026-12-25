# atom_gc

## Função

Heap de células indexado por `CellId`, handles e coletor mark-sweep do ATOM (MEM-02 a MEM-04). O payload é genérico (`CellData`), para que `atom_objects` defina strings, objetos e arrays sem inverter a dependência `value -> gc -> objects`.

## API

- `Heap<P: CellData>`: `new()` (lê `ATOM_GC_STRESS=1`), `with_stress(stress)`, `with_roots(roots)`, `with_roots_and_stress(roots, stress)`, `alloc(data) -> Result<Value, GcError>`, `get`/`get_mut`, `collect() -> CollectionStats`, `roots() -> RootSet`, `set_limit`, contadores `live_count`, `allocations`, `collections`.
- `Cell<P>`: cabeçalho `kind()`, `flags`, `marked()` e payload `data()`/`data_mut()`.
- `CellData`: `kind() -> CellKind` e `trace(&mut Tracer)`; `Tracer::mark`/`mark_value`; `write_ref` centraliza a escrita de referências.
- `RootSet`: `pin(value) -> RootGuard`, `handle_scope() -> HandleScope` e `rooted_array(len, fill) -> RootArray`; `HandleScope::handle(value) -> Handle<'_>`; `Handle::get() -> Value`; `RootArray` é um vetor de slots raiz com `len`, `get`, `set`, `fill` (frames do interpretador).
- `GcError::OutOfMemory`, `CollectionStats { live, freed }`.

## Invariantes

- Todo `Value` mantido durante uma alocação precisa estar em um handle, `RootGuard` ou outro slot alcançável.
- Toda escrita de referência passa por `write_ref` (barreira central; mark-sweep atual ainda não tem custo incremental).
- Com `ATOM_GC_STRESS=1`, cada `alloc` coleta antes de alocar; o valor recém-alocado precisa ser enraizado antes da próxima alocação.
- `Handle<'scope>` empresta o `HandleScope` e não escapa do escopo; o índice 0 nunca é um `CellId` válido.
- Sem `unsafe` na implementação atual; `unsafe` é permitido aqui com `// SAFETY:`.
- Sem efeitos colaterais em `debug_assert!`.
