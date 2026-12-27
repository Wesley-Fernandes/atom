# Estudo: o que aproveitar do V8 para a velocidade do ATOM

Data: 2026-12-27
Escopo: mecanismos do V8 que mais afetam velocidade, mapeados para o estado atual do
ATOM e para os benchmarks de `tests/speed/`.

Este é um documento de estudo para orientar melhorias. Nada aqui foi copiado de código
do V8. Trechos do V8 só devem ser portados depois de checar a licença (BSD-3-Clause) e
com atribuição.

Fontes principais:

- V8, visão geral e camadas: <https://chromium.googlesource.com/v8/v8/+/main/docs/overview.md>
- Tipos de execução (Ignition, Sparkplug, Maglev, TurboFan/Turboshaft):
  <https://chromium.googlesource.com/v8/v8.git/+/main/docs/runtime/tiering.md>
- Hidden classes e inline caches:
  <https://chromium.googlesource.com/v8/v8/+/refs/heads/main/docs/runtime/hidden-classes-and-ics.md>
- Campos e elements kinds:
  <https://chromium.googlesource.com/v8/v8/+/HEAD/docs/objects/fields-and-elements.md>
- Blog: elements kinds <https://v8.dev/blog/elements-kinds>, fast properties
  <https://v8.dev/blog/fast-properties>, Sparkplug <https://v8.dev/blog/sparkplug>,
  Maglev <https://v8.dev/blog/maglev>
- Ignition (dispatch encadeado):
  <https://chromium.googlesource.com/v8/v8/+/HEAD/docs/interpreter/interpreter-ignition.md>
- OrderedHashTable (Map/Set):
  <https://chromium.googlesource.com/v8/v8/+/HEAD/src/objects/ordered-hash-table.h>
- Builtins em Torque/CSA: <https://v8.dev/docs/torque-builtins>

---

## 1. Resumo executivo

Os maiores custos medidos no ATOM (comparando com `node --jitless`) estão em:

1. **Map/Set** (`map.ts` >120 s): implementação atual usa `Vec` com busca linear.
2. **TypedArray indexado** (`typedarray.ts` >120 s): `arr[i]` não usa o buffer; vira
   propriedade comum com uma shape nova por índice.
3. **Acesso a propriedade** (`array.ts`, `class.ts`, `spread.ts`, `loop.ts`): cada
   acesso monta chaves ocultas e procura por nome em shape/`HashMap`.
4. **Chamada de função/builtin** (`functional.ts`, `regexp.ts`, `map.ts`, `generator.ts`):
   custo de ~1–25 µs por chamada/callback.
5. **Alocação e formatação** (`spread.ts`, `alocation.ts`, `loop.ts`): objetos/arrays
   novos por iteração e `console.log` com template string.

O V8 resolve esses mesmos problemas com, nesta ordem de retorno para o ATOM:

| Prioridade | Ideia do V8 | Onde o V8 faz | Efeito esperado nos benchmarks |
|---|---|---|---|
| P0 | `OrderedHashTable` para `Map`/`Set` (hash + ordem de inserção) | `src/objects/ordered-hash-table.*`, `src/builtins/collections.tq` | `map.ts` de >120 s para poucos segundos (ou menos) |
| P0 | Acesso indexado a `TypedArray` direto no buffer | `src/builtins/builtins-array-gen.cc` (`LoadJSTypedArrayDataPtr`), elements fast path | `typedarray.ts` de >120 s para segundos |
| P0 | Caminho rápido de propriedade: shape + slot direto, sem alocar chave | Maps/Transitions + ICs | `array.ts`, `spread.ts`, `class.ts` |
| P1 | Inline caches e `FeedbackVector` | `src/ic/`, `src/objects/feedback-vector.*` | acesso a propriedade e chamadas no JIT |
| P1 | Builtins em Torque/CSA com fast path por tipo de receptor | `src/builtins/*.tq`, `builtins-*-gen.cc` | `functional.ts`, `regexp.ts`, `map.ts`, `array.ts` |
| P1 | Fast path de chamada JS (frames baratos, sem alocar por chamada) | `InterpreterEntryTrampoline`, `Call`/`Construct` | `functional.ts`, `class.ts`, `recursion.ts` |
| P2 | Elements kinds completos e packed/holey | `src/objects/elements-kind.h` | `array.ts`, `spread.ts` |
| P2 | Strings: seq/cons/slice + cache de número→string | `src/objects/string.*`, `src/objects/intl-objects`… | `strings.ts`, `loop.ts`, `json.ts` |
| P2 | Dispatch encadeado do interpretador (Ignition) | `src/interpreter/interpreter-assembler.cc` | todos os laços |
| P3 | JIT em camadas (Sparkplug → Maglev → TurboFan) | `src/baseline/`, `src/maglev/`, `src/compiler/` | todos os testes de cálculo e chamada |
| P3 | Alocação bump-pointer e GC geracional | `src/heap/` | `alocation.ts`, `spread.ts`, `class.ts` |

O ATOM já tem algumas peças do desenho do V8:

- **Valores imediatos** (`int32`, `bool`, `empty`, `undefined`) em `atom_value::Value`.
- **Shapes com transições** em `crates/atom_objects/src/shape.rs` (equivalente a `Map`/
  `TransitionArray`).
- **Elements kinds** no array: `Int32`, `Double`, `Generic`
  (`crates/atom_objects/src/array.rs`), como no V8.
- **Interpretador de registradores com acumulador**, bytecode u16 com operandos u32 e
  `decode_verified` (Ignition também é registrador + acumulador).
- **JIT baseline + OSR** em `crates/atom_jit`, com subset inteiro.

O que falta é o que o V8 coloca *em cima* dessas peças: índices/hashes rápidos, fast
paths por tipo e inline caches.

---

## 2. Como o V8 executa código (referência rápida)

Pipeline do V8:

1. **Ignition (interpretador)**: executa bytecode e coleta feedback de tipos e shapes
   num `FeedbackVector` por função.
2. **Sparkplug (baseline JIT)**: traduz bytecode para código nativo numa passada linear,
   sem IR, e nunca desotimiza. Usa os mesmos builtins/ICs do Ignition. Ganho relatado:
   ~5–10% em Speedometer e ~20–40% na comparação de dispatch (fontes variam por carga).
3. **Maglev (médio)**: compila com SSA consumindo o feedback; inlina acessos
   monomórficos e desboxa números.
4. **TurboFan/Turboshaft (topo)**: otimizações agressivas (escape analysis, range
   analysis, etc.).

Duas ideias transversais:

- **ICs (inline caches)**: cada load/store tem um slot de feedback. Na primeira execução
  o V8 faz a busca completa e guarda `(Map, handler)`. Nas próximas, compara o `Map` do
  objeto com o guardado e executa o handler (ex.: "ler campo no offset 3"). Estados:
  uninitialized → monomorphic → polymorphic → megamorphic.
- **Builtins em Torque/CSA**: código gerado para atuar como stubs nativos com checks
  rápidos de tipo (ex.: `Array.prototype.filter` com fast path para JSArray e fallback
  lento). Non-fast paths chamam runtime.

Para o ATOM, a ordem útil é: primeiro copiar as **ideias de estrutura de dados e fast
paths** (P0), depois **ICs/feedback** (P1), e só bem depois pensar em JIT mais amplo.

---

## 3. Mecanismos do V8 → estado no ATOM → o que fazer

### 3.1 Valores

**V8**: Smi (inteiro pequeno sem alocar) com tag de 1 bit; ponteiros comprimidos (cage);
doubles em `HeapNumber` (alocam). Em 64 bits modernos o tag fica nos bits baixos.

**ATOM**: `Value` é `u64` com tags (`TAG_INT32`, `TAG_CELL`, etc.), então Smi já existe e
`f64` não aloca, o que é uma vantagem. `Value::as_int32/f64` são checagens de bits.

Ação: nada urgente aqui. O desenho do `Value` já está no nível do V8 (semelhante ao
QuickJS). O ganho está em *como* os opcodes e builtins usam o `Value`.

### 3.2 Hidden classes (Maps) e transições

**V8**: todo objeto começa com `Map`; objetos criados da mesma forma compartilham
transições e terminam no mesmo `Map`. O `DescriptorArray` fica no shape; o objeto guarda
os valores em slots fixos. Adicionar propriedade é transitar; remover/alterar
representação é mais raro. `Map` tem ponteiro direto de transição quando há um só filho
(comum em construtores).

**ATOM**: `ShapeTable` já implementa transições de adição e remoção
(`crates/atom_objects/src/shape.rs`). Cada `Shape` guarda `keys: Vec<PropertyKey>` e
`index: HashMap<PropertyKey, u32>`. Objetos guardam `ShapeId` e `Vec<Value>`
(`crates/atom_objects/src/object.rs`).

Problemas concretos para acesso quente:

1. **Chave oculta por acesso**: `lookup_object_property`
   (`crates/atom_interp/src/object.rs:234`) monta `accessor_key(b'g', key.as_utf16())`
   a cada objeto da cadeia de protótipo, e `find_setter` faz o mesmo. Cada chave oculta é
   um `PropertyKey` (Vec<u16>). Em `object.rs:230`, `is_length_key` faz
   `"length".encode_utf16().collect::<Vec<u16>>()` a **cada checagem** — alocação por
   acesso a propriedade em array.
2. **Busca em shape**: `find_units` faz varredura linear da lista de chaves
   (`shape.rs:115`). `find` usa `HashMap<PropertyKey, u32>`; hashear `PropertyKey`
   (Vec<u16>) não é grátis.
3. **Transição custosa**: `insert_key` clona `keys` e `index` inteiros a cada shape nova
   (`shape.rs:145-170`). Igual ao `DescriptorArray` compartilhado do V8? Não: o V8
   compartilha descritores entre maps encadeados; aqui cada shape copia tudo. Para
   objetos com muitas propriedades (ou **TypedArray sem acesso indexado**, onde
   `arr[i]` cria uma propriedade "i" — ver 3.5) o custo explode.
4. **Chaves internas misturadas**: `proto`, `fun`, `native`, acessores `g`/`s` e
   ligações estão na mesma shape, com prefixo U+0000. O V8 tem campos separados no
   objeto (`prototype_or_initial_map`, accessors em descriptor, etc.). Cada chamada
   `get_proto` busca a chave oculta `proto` na shape.

Ação (P0/P1):
- Guardar a chave de `length` como `const`/`PropertyKey` estática e comparar sem alocar.
- Ter `proto` como campo do `ObjectData` (ou shape raiz já com slot fixo), não chave.
- Manter um **cache de PropertyKey internada** para nomes constantes: o compilador já
  usa constantes; a VM pode guardar a `PropertyKey` pré-montada ao lado da constante
  para `GetProp`/`SetProp` com nome. (Sem feedback/IC completo ainda.)
- `Shape`: índice ordenado por `PropertyKeyId` (u32 internado) em vez de hashear
  `Vec<u16>`; transições por `(shape, KeyId)`.
- Opcional: `ShapeTable::insert_key` compartilhar prefixo em vez de clonar listas.
- Adicionar acesso direto para o caso mais comum: objeto com shape X, chave estática
  conhecida → slot fixo, sem percorrer protótipo (checar proto antes).

### 3.3 Inline caches e FeedbackVector

**V8**: cada bytecode `LdaNamedProperty`/`StaNamedProperty`/`LdaKeyedProperty`/`Call`
tem slot de feedback. IC monomórfico guarda `Map` + handler; polimórfico guarda até N
pares; megamórfico cai na busca lenta. O feedback também alimenta o Sparkplug/Maglev,
que inlinam o handler diretamente no código.

**ATOM**:
- Sem feedback. O JIT baseline (`crates/atom_jit/src/codegen.rs`) faz análise estática
  e só aceita um subset inteiro (`static_supported`), sem propriedades, arrays, strings
  ou chamadas (`Call`). Por isso os benchmarks quase não usam JIT.
- O interpretador sempre faz lookup completo.

Ação (P1):
- Introduzir um vetor de feedback por função (alocado na primeira execução, indexado por
  pc de instruções de propriedade e chamada):
  - `GetProp`/`SetProp` por nome: cache `(ShapeId, slot, proto)` → se shape e proto
    batem, retorna o valor direto.
  - `KeyedGet`: cache `(ShapeId, ElementsKind, ...)` + checagem de índice inteiro.
  - `Call`: cache `(callee FunctionInfo ptr, arity)` para pular lookup de callee.
- Usar o mesmo feedback no JIT: estender `static_supported`/emit para `GetProp` com IC
  e chamadas diretas quando monomórfico.
- Estado do IC: contar acertos e degradar como o V8 (mono → poly → mega) para não
  pagar buscas em código com muitos formatos.

Estimativa: é a maior alavanca depois dos P0, porque ataca `array.ts`, `spread.ts`,
`class.ts` e `loop.ts` ao mesmo tempo.

### 3.4 Elements kinds

**V8**: `PACKED_SMI_ELEMENTS`, `HOLEY_SMI_ELEMENTS`, `PACKED_DOUBLE_ELEMENTS`,
`HOLEY_DOUBLE_ELEMENTS`, `PACKED_ELEMENTS`, `HOLEY_ELEMENTS`. Transição só do mais
específico para o mais geral. Arrays "fast" têm `elements` como `FixedArray`/
`FixedDoubleArray`; `push`/`pop`/indexação evitam coerções e checam um bit de kind.

**ATOM**: `ArrayElements` já tem `Int32(Vec<Option<i32>>)`, `Double(Vec<Option<f64>>)` e
`Generic(Vec<Value>)`, com flag `holey` (`crates/atom_objects/src/array.rs`). É o mesmo
desenho geral. A diferença está no caminho de execução e nos builtins:
- `array.ts` (1M `push` + 1M leituras) levou 9,0 s (~4,5 µs/op) contra 79 ms do Node
  `--jitless`. O custo por `push` inclui: chamada de builtin via `NativeFn`
  (`fn(&mut dyn BuiltinHost, ...)`), `Value` de argumentos, lookup `push` no protótipo
  (com as chaves ocultas citadas em 3.2) e o `array_set` com checagem de kind/crescimento.
- A leitura `lista[i]` monta `PropertyKey` a partir de `i` (chave numérica) e vai em
  `get_property` → `lookup_object_property` → `key.array_index()`.

Ação (P0/P1):
- Fast path no interpretador para `GetElem`/`SetElem` em array **antes** de
  `get_property`: se `Value` é HeapCell::Array e a chave é int, chamar `array_get`/
  `array_set` com `usize` direto, sem `PropertyKey`.
- Opcode dedicado para `arr.push(x)`/`arr.length`/`arr[i]` (ou inlining no
  interpretador para callee conhecido e nativos como `push` sem monkey-patch; checar
  `mapa`/protótipo). O V8 faz isso nos builtins Torque com `FastJSArray`.
- `array_push` em `atom_objects` com crescimento geométrico (verificar se `Vec::push`
  já é amortizado; o custo medido indica que domina é a camada acima, não o `Vec`).

### 3.5 Builtins rápidos (Torque/CSA) e estruturas de dados

**a) Map/Set** — o pior caso atual (`map.ts` >120 s).

O V8 usa `OrderedHashTable` (`OrderedHashMap`/`OrderedHashSet`):
- Um array de buckets (potência de 2) e uma tabela de dados em ordem de inserção, com
  `chain` por entrada para resolver colisões.
- `SameValueZero` em chaves; hash para strings/objetos/Smi com cache de hash code
  (`v8.dev/blog/hash-code`).
- Iteração é percorrer a tabela de dados; não precisa ordenar nem copiar.

O ATOM (`crates/atom_builtins/src/std05_collections.rs`):
- `MapData { entries: Vec<(Value, Value)> }` (linha 10). `map_set` (linha 268) e
  `map_get` (linha 292) usam `.position(...)` — **busca linear O(n)**.
- `SetData { values: Vec<Value> }`; `set_add`/`set_has` (linhas 398–439) usam
  `.any(...)`/`.position(...)` — busca linear.
- `iterable_snapshot()` clona o `Vec` inteiro (linhas 25 e 47).
- Em `map.ts`: 100 000 chaves distintas, 2M `set` + 2M `get` + 2M `add`. Com busca
  linear, o total é ~200 bilhões de comparações. É a causa direta do timeout.

Ação (P0): implementar `OrderedHashMap`/`OrderedHashSet` em Rust (próprio, inspirado no
desenho, não copiado):
- `buckets: Vec<u32>` + `entries: Vec<Entry>` + `chain: Vec<u32>`; `SameValueZero`;
  hash de `Value` (Smi direto; string por conteúdo com cache; objeto por identidade/cell
  id).
- `trace`/GC marca chaves e valores das entradas.
- Manter a iteração em ordem de inserção para `Symbol.iterator`/`forEach`.
- Ganho esperado: `map.ts` sai de >120 s para provavelmente perto do custo do laço.

**b) TypedArray** — segundo pior caso (`typedarray.ts` >120 s).

O V8: `JSTypedArray` tem ponteiro externo para os dados (`data_ptr`) + kind de elemento;
o load/store indexado checa `index < length` (e detached) e lê/escreve direto; o
`elements` fast path também é usado por `Array.prototype` builtins
(`LoadJSTypedArrayDataPtr` em `builtins-array-gen.cc`).

O ATOM (`crates/atom_builtins/src/std09_buffers.rs`):
- `TypedArrayData { kind, buffer: CellId, byte_offset, length }` (linha 69) só tem
  métodos (`.set`, `.subarray`, etc.). **Não há interceptação de acesso indexado**:
  `arr[i] = v` em `set_property`/`define_own_data` (`crates/atom_interp/src/object.rs:
  360-389`) resolve o "backing" (`host_impl.rs:153` cria um objeto comum de backing por
  builtin) e grava a propriedade `"i"` nesse objeto com `object_set`.
- Resultado: 10M índices distintos viram 10M propriedades com shape nova (e
  `insert_key` clonando listas — ver 3.2) e 10M chaves `"i"` na leitura. Daí o timeout.

Ação (P0):
- Adicionar `get_index`/`set_index` no `BuiltinPayload`/host para `TypedArrayData` (e
  `DataView`/ArrayBuffer se fizer sentido), chamados por `get_property`/`set_property`
  quando a chave é índice inteiro.
- Ler/escrever no buffer por `kind` (`Uint32` etc.), checando faixa e reviver de buffer
  destacado; retornar `Value::from_f64`/int.
- No interpretador, fast path dedicado para `KeyedGet`/`KeyedSet` com receptor builtin
  antes de montar shape/chave oculta.
- Fast path para `this.length` de `TypedArray`.

**c) Array callbacks (`filter`/`map`/`reduce`)** — `functional.ts` 18,9 s.

O V8: `array-filter.tq`/`builtins-array-gen.cc` têm fast path `FastArrayFilter` para
JSArray com `FastJSArray` e callback chamado normalmente; não há diferença de linguagem,
mas o loop e o acesso a elementos são nativos (sem interpretador no meio), e o callback
cai no call path rápido / JIT.

No ATOM: os builtins são `NativeFn`; cada iteração chama o callback de volta via
`host.call` → VM → `push_js_call`, com custo de ~3 µs por callback. O caminho de
chamada JS (3.6) é o gargalo.

Ação (P1): acelerar `push_js_call`/invocação de função (ver 3.6) em vez de reescrever
os builtins; opcionalmente `filter`/`map` com loop direto sobre `ArrayElements` para
evitar lookups repetidos de `length`/índices.

**d) RegExp** — `regexp.ts` 15,5 s.

O V8 tem `irregexp` compilado (JIT) e `RegExpExecArray` alocado. O ATOM tem motor
próprio em `crates/atom_builtins/src/std06_regexp.rs` (985 linhas). 600k `exec` em
15,5 s ≈ 25 µs cada, incluindo: chamada de builtin, array de resultado, coerções,
`m[2] ?? 0`, `Number(...)`. Ação (P2): perfilar antes; provavelmente o maior ganho vem
de reduzir alocação/coerção por resultado e de fast path de `Number(string)` (ver 3.4/3.6),
não de portar irregexp.

**e) String/Number e `console.log`** — `loop.ts` 13,4 s (100k `console.log` com
template), `strings.ts` 1,7 s, `json.ts` 0,72 s.

O V8 usa strings cons/sliced/thin para concatenação e cache de número→string; o
`console.log` em Node passa por stream com buffer e `util.format`.
No ATOM: `console.log` provavelmente monta a string formatada e escreve a cada linha;
um `Value` de string é `StringData` linear (ver `crates/atom_objects/src/string.rs`).
Ação (P2): medir separadamente formatação vs escrita; buffer de saída no `console.log`
quando stdout não é TTY; cache de `i32`→string; evitar `encode_utf16`/`String` temporária
na formatação.

### 3.6 Caminho de chamada e frames

**V8**: `InterpreterEntryTrampoline` e stubs de `Call`/`Construct` criam frame com
`push` e ponteiro para `BytecodeArray`/`FeedbackVector`; não há alocação por chamada
para `arguments` a menos que usado; `CallIC` guarda o alvo.

**ATOM**: a Fase A.5 já tirou muito do peso (argumentos crus em slots, sem array de
`arguments` sempre, células só quando necessário). Ainda assim, `f0()`/`f1(a)` medidos no
doc ficam em ~1,1–1,3 µs por chamada, e `functional.ts` em ~3 µs por callback.

Ação (P1): medir `push_js_call` (`crates/atom_interp/src/function.rs`) com um microbench
e perfil; candidatos: reutilizar frames, evitar `Rc::clone` de `FunctionInfo`, cachear
o `FunctionInfo`→`FrameLayout` (número de registradores), evitar `RootGuard`/`pin` por
chamada quando o frame já enraíza os slots, e fast path para chamada de função JS
conhecida (sem `get_property` do callee).

### 3.7 Alocação e GC

**V8**: alocação bump-pointer em semi-espaço young (poucas instruções por objeto),
GC geracional (Scavenger) + marking incremental.

**ATOM**: `crates/atom_gc` (heap com células, `HeapCell` enum com `Box<dyn BuiltinPayload>`
para builtins). `alocation.ts` 2,3 s vs 45 ms do Node `--jitless` (~52×); `spread.ts`
com várias alocações por iteração (36,3 s). Ação (P2): medir custo de `heap.alloc` e
`Box` de payload; para builtins quentes (Map/Set/RegExp) usar payload concreto em vez de
`Box<dyn>` se possível; verificar se o GC é a maior parte em `alocation.ts` (medir com
contadores). O V8 não tem um equivalente direto para `HeapCell` enum; o desenho importa
menos que o custo por alocação.

### 3.8 JIT em camadas

**V8**: Ignition → Sparkplug → Maglev → TurboFan. Sparkplug é o modelo mais próximo do
nosso `crates/atom_jit`: traduz bytecode para nativo numa passada, sem IR, usando os
mesmos stubs/ICs do interpretador, e não desotimiza. Maglev e TurboFan só entram com
feedback confiável e orçamento de compilação maior.

**ATOM**: `atom_jit` já tem JIT baseline + OSR com subset inteiro e deopt por overflow/
divisão inexata. `static_supported` (`codegen.rs`) cobre `LoadReg`, `LoadRegTdz`,
`LoadTdz`, `StoreReg`, aritmética, comparações, saltos, `Return` (modo Whole) e `LoadArg`.
Não cobre `Call`, propriedades, arrays, strings nem builtins.

Ação (P2/P3), em ordem:
1. Expandir o **baseline** para `Call` a função JS com alvo conhecido/monomórfico e
   para `GetProp` com IC (feedback), não para tudo.
2. `GetElem`/`SetElem` em array com elements kind, usando os fast paths de 3.4.
3. Só então considerar inlining e especialização (Maglev-like), com deopt.
4. Não perseguir TurboFan; o retorno está em ICs + fast paths de builtins primeiro.

### 3.9 Dispatch do interpretador (Ignition)

**V8 (Ignition)**: cada bytecode handler é código nativo gerado no build. O handler
termina buscando o próximo bytecode e saltando pela **dispatch table** (dispatch
encadeado/indireto), com estado do interpretador em registradores fixos da CPU
(acumulador, offset do bytecode, ponteiro para BytecodeArray, tabela, frame). Também há
pequenas otimizações de olhar adiante (ex.: `Star` seguinte é incorporado ao handler
anterior).

**ATOM**: `run_loop` em `crates/atom_interp/src/interp.rs` faz `match` central em Rust
sobre `Op`, com `decode_verified` por instrução e `frame_mut()` por instrução; o
acumulador e os registradores ficam em slots do `SlotArray`, acessados por métodos.
O Rust compila o `match` para um salto tabelado (jump table), então o custo dominante
provavelmente não é o switch em si, e sim: (a) acesso a frame/slots, (b) construir
operandos/valores, (c) handlers de opcodes que fazem lookup completo, (d) decodificação.
Medir com perfil antes de investir em dispatch encadeado em Rust (é difícil replicar o
encadeamento do Ignition sem assembly/JIT).

Ação (P2):
- Micro-otimizações no loop: manter `pc`/ponteiro do código em variável local,
  decodificação inline, evitar bounds checks em hot path, superinstruções para pares
  comuns (ex.: `LoadReg`+`Add`+`StoreReg`, `IncReg`/`DecReg` com branch).
- Só considerar dispatch encadeado com handlers gerados/JIT se o perfil mostrar que o
  dispatch é fração relevante.

---

## 4. Mapa benchmark → causa → mecanismo do V8

| Teste | Atom (medido) | Node `--jitless` | Causa principal suspeita | Mecanismo do V8 | Prioridade |
|---|---:|---:|---|---|---|
| `map.ts` | timeout >120 s | 459 ms | `Map`/`Set` com `Vec` e busca linear | `OrderedHashTable` com hash | **P0** |
| `typedarray.ts` | timeout >120 s | 552 ms | `arr[i]` vira propriedade comum no backing; sem access indexado | data pointer + elements kind | **P0** |
| `array.ts` | 9 040 ms | 79 ms | chamada de `push` + lookup de propriedade + `lista[i]` com chave oculta/alocação | fast path de array + IC | **P0/P1** |
| `spread.ts` | 36 335 ms | 861 ms | alocação por iteração + lookup/escrita de propriedades | shapes + IC + alocação rápida | P0/P1 |
| `functional.ts` | 18 874 ms | 171 ms | chamada JS/builtin por callback (~3 µs) | call path rápido | P1 |
| `regexp.ts` | 15 468 ms | 224 ms | custo por `exec` + alocações/coerções | irregexp JIT + `Number` fast path | P2 |
| `loop.ts` | 13 358 ms | 822 ms | `console.log`/template string (I/O + formatação) | strings + buffered console | P2 |
| `sort.ts` | 38 911 ms | 410 ms | builtin lento + callbacks/chamadas de comparação | builtins Torque + sort nativo | P2 |
| `generator.ts` | 10 869 ms | 214 ms | frame de gerador + protocolo `for...of` | suspensão barata + iterator builtins | P2 |
| `class.ts` | (não medido) | 308 ms | `new` + métodos + propriedades | shapes + IC + call path | P1 (medir) |
| `recursion.ts` | (não medido) | 1 142 ms | chamada JS (fib) | call path + JIT | P1 (medir) |
| `requests.ts` | (não medido) | 145 ms | loader ESM `node:*`/servidor HTTP | (não é V8) | validar compatibilidade |
| `alocation.ts` | 2 349 ms | 45 ms | alocação/GC | young gen + bump allocation | P2 |
| `strings.ts` | 1 717 ms | 51 ms | concatenação/coerção | cons strings + cache | P2 |
| `json.ts` | 723 ms | 18 ms | `JSON.stringify/parse` + strings | builtins nativos/JSON | P2 |
| `math.ts` | 3 010 ms | 85 ms | chamadas de `Math.*`/coerções | inlining de Math no JIT | P2 |
| `bigint.ts` | 1 129 ms | 33 ms | aritmética BigInt | representação otimizada | P2 |
| `promise.ts` | 4 063 ms | 28 ms | microtasks/alloc | promises otimizadas (JIT) | P3 |
| `calculate.ts` | 6 611 ms | 260 ms | interpretador + JIT limitado | Ignition/Sparkplug | P2 |
| `buffer.ts` | 235 ms | 27 ms | overhead de chamadas de Buffer | fast path de builtins | P2 |

Observação: a coluna Atom é do run de 2026-12-27 (`bench.mjs`, binário release local).
`class`, `recursion` e `requests` ficaram sem medição neste run.

---

## 5. Plano sugerido por fases (com como medir)

Medir sempre com `node bench.mjs --only atom --bench <arquivo.ts> --timeout <ms>` e
comparar com `node --jitless`. Rodar **um benchmark por vez** nos pesados. Antes/depois
de cada mudança, guardar o número.

### Fase 0 — corrigir os dois timeouts (P0, baixo risco)
1. `OrderedHashMap`/`OrderedHashSet` para `Map`/`Set` em `std05_collections.rs`
   (hash de `Value` + ordem de inserção + `trace` no GC).
   Medir: `map.ts`.
2. Acesso indexado a `TypedArray` (get/set no buffer por kind, faixa e detached) pela
   via `get_property`/`set_property` + fast path no interpretador.
   Medir: `typedarray.ts`.
3. Checar `map.ts`/`typedarray.ts` também por compatibilidade (iteração, `length`,
   `sameValueZero`, transições de tipo de elemento).

### Fase 1 — acesso a propriedade e array (P0/P1)
4. Chave `length` estática (sem `Vec` por checagem) e `proto` como campo do objeto em
   vez de chave oculta na shape.
5. `KeyId` internado (u32) no lugar de `PropertyKey` (Vec<u16>) em shapes/transições;
   `find` O(1) com índice de `PropertyKeyId`; `insert_key` sem clonar tudo.
6. `GetElem`/`SetElem` com inteiro direto em array, antes de criar `PropertyKey`.
7. Fast path de `arr.push`/`length` (checar monkey-patch e protótipo; fallback para
   lookup normal).
   Medir: `array.ts`, `spread.ts`, `class.ts`.

### Fase 2 — chamadas e feedback (P1)
8. Perfilar `push_js_call`; reduzir alocações/guards por chamada; fast path para callee
   conhecido.
   Medir: `functional.ts`, `generator.ts`, `recursion.ts` (quando medido).
9. `FeedbackVector` por função + ICs para `GetProp`/`SetProp`/`KeyedGet`/`Call` no
   interpretador e usados pelo JIT baseline (`GetProp` monomórfico e `Call` direto no
   subset).
   Medir: `class.ts`, `array.ts`, `calculate.ts`.

### Fase 3 — builtins e formatação (P2)
10. Fast paths dos builtins de array (`filter`/`map`/`reduce`/`sort`) e de número/
    string (`Number("123")`, cache i32→string); `console.log` com buffer e formatação
    mais barata.
    Medir: `functional.ts`, `regexp.ts`, `loop.ts`, `json.ts`, `strings.ts`.
11. Investigar `Math.*` (fast path sem despacho de builtin) e BigInt.
12. Perfil de alocação/GC em `alocation.ts`/`spread.ts`; reduzir `Box<dyn>` e custos de
    `alloc`.

### Fase 4 — JIT (P2/P3)
13. Expandir o baseline para `Call` direto, `GetElem`/`SetElem` em array e `GetProp`
    com IC.
14. Só depois pensar em inlining/especialização com deopt (estilo Maglev).

### Ferramentas de medição sugeridas
- Contadores por benchmark (tempo em builtin, tempo em lookup de propriedade) — um
  `--stats` simples no interpretador já ajuda.
- Variantes dos benchmarks com 1/10 de iterações para validar hipóteses rápido.
- Nunca rodar os pesados em lote no shell com timeout curto: um por vez.

---

## 6. O que NÃO copiar e armadilhas

- **Não portar C++ do V8** (`src/objects`, `src/builtins`, `src/interpreter`): é
  acoplado ao modelo de ponteiros comprimidos, `Isolate`, `Handle`, `Tagged` e ao
  gerador Torque/CSA. O custo de adaptação é maior que reimplementar a ideia em Rust.
- **`src/ic/` e `src/compiler/`** idem: dependem de todo o pipeline de feedback, maps
  e deopt do V8.
- **O que vale estudar como desenho (não copiar)**: `ordered-hash-table` (hash +
  ordem de inserção), `elements-kind` (transições de kind), IC state lattice
  (mono/poly/mega), layout do `Map`/`DescriptorArray`/`TransitionArray`, dispatch
  encadeado do Ignition, fast paths dos builtins de array/TypedArray/collections.
- **Licença**: V8 é BSD-3-Clause; se algum trecho pequeno for portado, manter o aviso de
  copyright e a licença, e registrar no commit.
- **Armadilha de design**: o V8 aceita complexidade alta porque tem anos de feedback
  de produção; no ATOM, cada camada precisa de medição antes/depois. O maior perigo é
  construir feedback/IC antes dos fast paths de estrutura de dados (Map/Set/TypedArray/
  array), que dão ganho imediato e barato.

---

## 7. Próximo passo imediato recomendado

1. Implementar o `OrderedHashMap`/`OrderedHashSet` (Fase 0.1) e medir `map.ts`.
2. Implementar o acesso indexado a `TypedArray` (Fase 0.2) e medir `typedarray.ts`.
3. Medir `class.ts`, `recursion.ts` e `requests.ts` para fechar a tabela.
4. Só depois abrir a Fase 1 (chaves/`KeyId`, fast path de array/propriedade).
