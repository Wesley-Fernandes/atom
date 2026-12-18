# atom_objects

## Função

Strings Latin-1/UTF-16, ropes e internamento (MEM-05), objetos com shapes/hidden classes (MEM-06) e arrays por tipo de elemento (MEM-07), sobre o heap genérico de `atom_gc`. Define `HeapCell`/`JsHeap` e mantém propriedades e strings em UTF-16; as traits para isolar `atom_interp` de `atom_builtins` entram nas fases seguintes.

## API

- Strings: `StringData::{Linear, Rope}`, `LinearStorage::{Latin1, Utf16}`, `alloc_string`, `concat_strings`, `string_len`, `string_units`, `StringInterner` (`intern_units`, `intern_string`, `contains`, `len`).
- Chaves/shapes: `PropertyKey` (UTF-16 e `array_index`), `ShapeId`, `ShapeTable` (transições de adição/remoção compartilhadas).
- Objetos: `ObjectData`, `alloc_object`, `object_get`, `object_set`, `object_delete`, `object_has_own`, `object_own_keys`.
- Arrays: `ElementsKind::{Int32, Double, Generic}`, `ArrayData`, `alloc_array`, `array_get`, `array_set`, `array_delete`, `array_set_length`, `array_length`, `array_kind`, `array_is_holey`.
- `HeapCell::{String, Object, Array}`, `JsHeap = Heap<HeapCell>`, `ObjectError`.

## Invariantes

- Strings são UTF-16; surrogates isolados são preservados; `String` do Rust só aparece em bordas/testes.
- Ropes guardam `CellId` dos filhos; `string_units` achata com pilha explícita.
- Strings internadas ficam presas ao `RootSet` por `RootGuard`; soltar o `StringInterner` libera as raízes.
- A ordem de `object_own_keys` segue `[[OwnPropertyKeys]]`: índices de array crescentes, depois chaves nomeadas por inserção.
- Toda escrita de `Value` em objeto/array passa por `write_ref`; `object_set`/`array_set` não alocam células.
- Arrays usam armazenamento denso até o maior índice escrito; transições `Int32 -> Double -> Generic` são irreversíveis e buracos ligam a flag `holey`.
- `atom_interp` e `atom_builtins` não dependem um do outro (traits virão nas próximas fases).
- `unsafe` é permitido aqui, sempre com `// SAFETY:`; a implementação atual não usa `unsafe`.
