# ADR 0007 — Strings, shapes e arrays sobre células do heap

- Status: aceita
- Data: 2026-12-18
- Tarefas relacionadas: MEM-05, MEM-06, MEM-07

## Contexto

A Fase 2 precisa guardar strings, objetos e arrays nas células do `atom_gc` sem
inverter a dependência `value -> gc -> objects`, preservar a semântica UTF-16
(com surrogates isolados), manter a ordem de enumeração de propriedades da
especificação ECMAScript e transicionar tipos de elementos de array de forma
observável e testável.

## Decisão

1. **Payload genérico.** `atom_gc::Heap<P: CellData>` recebe de `atom_objects`
   o enum `HeapCell::{String, Object, Array}`. `CellData::trace` percorre as
   referências de cada variante, então o GC não conhece os tipos de objeto.
2. **Strings em UTF-16 com Latin-1 compacto.** `LinearString` usa Latin-1
   quando todas as unidades são `<= 0xFF` e UTF-16 nos demais casos. `Rope`
   guarda `CellId` das duas pontas e o comprimento cacheado; `string_units`
   achata com pilha explícita. `StringInterner` deduplica por conteúdo e prende
   cada string internada com um `RootGuard`.
3. **Shapes imutáveis com transições.** `ShapeTable` guarda uma árvore de
   shapes com cache de transições de adição e remoção; `ObjectData` guarda a
   `ShapeId` atual e os valores dos slots. As chaves são `PropertyKey` em
   UTF-16 e a ordem de inserção é preservada; `object_own_keys` ordena índices
   de array crescentes antes das chaves nomeadas, conforme `[[OwnPropertyKeys]]`.
4. **Arrays por tipo de elemento.** `ArrayData` tem `ElementsKind::{Int32,
   Double, Generic}` e uma flag `holey`, com armazenamento denso até o maior
   índice escrito. As transições são irreversíveis na direção `Int32 -> Double
   -> Generic`; buracos são `None` nos vetores numéricos e `Value::EMPTY` no
   vetor genérico. Escritas de `Value` em slots passam por `write_ref`.
5. **Erros em vez de panic.** Operações devolvem `ObjectError` (valor de tipo
   errado, shape inválida, comprimento acima de `u32`, memória esgotada); o
   crescimento usa `try_reserve`. A implementação não usa `unsafe`.

## Consequências

- Ainda não há símbolos nem descritores de propriedade (getters/setters,
  atributos); isso entra nas fases seguintes, e `PropertyKey` já preserva UTF-16
  para receber símbolos como categoria separada.
- Arrays esparsos grandes ainda materializam slots até o maior índice escrito;
  modo dicionário/esparso fica para otimização posterior. O limite de `length`
  é `u32` nesta versão.
- A tabela de shapes retém as chaves enquanto viver; formas muito dinâmicas
  podem crescer, como em engines com hidden classes.
- O internamento é opt-in (`StringInterner`); strings comuns não são presas
  automaticamente.
