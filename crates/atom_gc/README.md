# atom_gc

## Função

Heap do motor, alocação de células (MEM-02), handles e `HandleScope` (MEM-03) e coletor mark-sweep com modo `ATOM_GC_STRESS=1` (MEM-04). Prepara o terreno para um GC que move objetos e para o GC geracional (OPT-04).

## API

Ainda sem API pública; será definida na MEM-02/MEM-03.

## Invariantes

- Todo `Value` mantido durante uma alocação precisa estar em um handle.
- Toda escrita de referência no heap passa pela função de write barrier.
- A API impede ponteiro cru durante alocação (rooting preciso).
- Com `ATOM_GC_STRESS=1`, coleta a cada alocação; mudanças aqui e em `atom_objects` passam com stress ligado.
- `unsafe` é permitido aqui, sempre acompanhado de `// SAFETY:`.
- Sem efeitos colaterais dentro de `debug_assert!`.
