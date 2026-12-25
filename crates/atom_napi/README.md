# atom_napi

## Função

Implementação Node-API do ATOM (NA-01 a NA-05): exporta símbolos `napi_*`, trata o delay-load de `node.exe` no Windows, gerencia valores, referências, finalizers, handle scopes, async work e threadsafe functions.

## API

`NapiEnv`, `load_node_addon`, `init_in_process_module`, `resolve_napi_symbol`, `install_napi_dispatcher` e símbolos C ABI `napi_*` (`napi_module_register`, valores, objetos, funções, erros, `ArrayBuffer`/TypedArrays, handle scopes, references, `napi_wrap`/`napi_add_finalizer`, async work, threadsafe functions, promises, classes e `instance_data`).

## Invariantes

- Handles e referências são precisos para o GC; testes passam com `ATOM_GC_STRESS=1`.
- O carregamento de addons não pode derrubar o processo por entrada inválida.
- Fronteiras com código C respeitam a ABI do Node.js 26.
- `unsafe` é permitido aqui, sempre acompanhado de `// SAFETY:`.
- Não importa o interior do motor diretamente; fala por `atom_vm`.
