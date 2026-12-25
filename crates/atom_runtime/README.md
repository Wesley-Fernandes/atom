# atom_runtime

## Função

Runtime do ATOM: event loop com fases do Node e threadpool (RT-02), `nextTick`/timers/`setImmediate` (RT-03), loader ESM com resolução de módulos (RT-04), CommonJS e interop (RT-05), cache de bytecode (RT-07) e suporte a `watch` (RT-09/RT-10).

## API

`AtomRuntime`, `EventLoop`, `LoopPhase`, `ThreadPool`, `ModuleLoader`, `BytecodeCache`, `WatchState`, `ChildSupervisor`, `hot_reload_module`, `install_timers`, `run_event_loop` e `resolve_module_path`.

## Invariantes

- Só fala com o motor por `atom_vm`; não acessa o interior dos crates do motor.
- Um heap por thread; sem estado global compartilhado entre workers.
- O event loop usa `mio` (IOCP no Windows) e não assume bash ou make.
- Ordem de fases e microtasks igual à do Node.js 26.
- `unsafe` não é permitido neste crate.
