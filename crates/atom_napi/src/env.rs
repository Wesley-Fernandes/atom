use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, mpsc};

use atom_vm::{Value, VmContext};

use crate::types::{
    napi_async_complete_callback, napi_async_execute_callback, napi_callback, napi_env,
    napi_finalize, napi_handle_scope, napi_ref, napi_status, napi_threadsafe_function_call_js,
    napi_value,
};

/// Entrada de handle local mantida enraizada enquanto o `HandleScope` estiver aberto.
pub struct HandleSlot {
    pub value: Value,
    /// Mantém a célula viva no GC do `VmContext`.
    pub _guard: atom_vm::RootGuard,
}

pub struct HandleScopeState {
    pub start_slot: usize,
    pub escapable: bool,
    pub escaped: bool,
}

pub struct RefState {
    pub value: Value,
    pub refcount: u32,
    pub guard: Option<atom_vm::RootGuard>,
}

pub struct FinalizerEntry {
    pub finalize_cb: napi_finalize,
    pub data: *mut c_void,
    pub hint: *mut c_void,
}

pub struct CallbackRecord {
    pub cb: napi_callback,
    pub data: *mut c_void,
}

pub struct CallbackFrame {
    pub this: Value,
    pub args: Vec<Value>,
    pub data: *mut c_void,
}

pub struct AsyncWorkState {
    pub execute: napi_async_execute_callback,
    pub complete: napi_async_complete_callback,
    pub data: *mut c_void,
    pub cancelled: bool,
    pub completed: bool,
}

pub struct TsfnState {
    pub js_callback: Value,
    pub _guard: atom_vm::RootGuard,
    pub context: *mut c_void,
    pub call_js: napi_threadsafe_function_call_js,
    pub finalize_cb: napi_finalize,
    pub finalize_data: *mut c_void,
    pub refcount: usize,
    pub closing: bool,
    pub queue: Arc<Mutex<Vec<usize>>>,
}

// SAFETY: ponteiros opacos do usuário em TsfnState são sincronizados via Mutex antes do envio.
unsafe impl Send for TsfnState {}

pub struct DeferredState {
    pub resolved: Option<Result<Value, Value>>,
}

/// Ambiente Node-API associado a um `VmContext`.
pub struct NapiEnv {
    pub ctx: VmContext,
    pub handles: Vec<HandleSlot>,
    pub scopes: Vec<HandleScopeState>,
    pub refs: HashMap<usize, RefState>,
    pub next_ref_id: usize,
    pub wraps: HashMap<u32, (*mut c_void, FinalizerEntry)>,
    pub finalizers: Vec<FinalizerEntry>,
    pub callbacks: Vec<CallbackRecord>,
    pub callback_frames: Vec<CallbackFrame>,
    pub pending_exception: Option<Value>,
    pub instance_data: Option<(*mut c_void, Option<FinalizerEntry>)>,
    pub async_works: HashMap<usize, Box<AsyncWorkState>>,
    pub next_async_id: usize,
    pub completed_async_tx: mpsc::Sender<usize>,
    pub completed_async_rx: mpsc::Receiver<usize>,
    pub tsfns: HashMap<usize, Box<TsfnState>>,
    pub next_tsfn_id: usize,
    pub deferreds: HashMap<usize, DeferredState>,
    pub next_deferred_id: usize,
}

impl NapiEnv {
    pub fn new(ctx: VmContext) -> Box<Self> {
        let (completed_async_tx, completed_async_rx) = mpsc::channel();
        let mut env = Box::new(Self {
            ctx,
            handles: Vec::new(),
            scopes: Vec::new(),
            refs: HashMap::new(),
            next_ref_id: 1,
            wraps: HashMap::new(),
            finalizers: Vec::new(),
            callbacks: Vec::new(),
            callback_frames: Vec::new(),
            pending_exception: None,
            instance_data: None,
            async_works: HashMap::new(),
            next_async_id: 1,
            completed_async_tx,
            completed_async_rx,
            tsfns: HashMap::new(),
            next_tsfn_id: 1,
            deferreds: HashMap::new(),
            next_deferred_id: 1,
        });
        env.scopes.push(HandleScopeState {
            start_slot: 0,
            escapable: false,
            escaped: false,
        });
        env
    }

    /// Cria um `napi_value` enraizado no escopo atual.
    pub fn make_handle(&mut self, value: Value) -> napi_value {
        let guard = self.ctx.pin(value);
        let idx = self.handles.len() + 1;
        self.handles.push(HandleSlot {
            value,
            _guard: guard,
        });
        idx as napi_value
    }

    /// Lê o `Value` apontado por um `napi_value`.
    pub fn get_value(&self, handle: napi_value) -> Option<Value> {
        let idx = handle as usize;
        if idx == 0 {
            return None;
        }
        self.handles.get(idx - 1).map(|slot| slot.value)
    }

    pub fn open_scope(&mut self, escapable: bool) -> napi_handle_scope {
        let start_slot = self.handles.len();
        self.scopes.push(HandleScopeState {
            start_slot,
            escapable,
            escaped: false,
        });
        self.scopes.len() as napi_handle_scope
    }

    pub fn close_scope(&mut self, scope: napi_handle_scope) -> napi_status {
        let expected = self.scopes.len();
        if (scope as usize) != expected || expected <= 1 {
            return napi_status::napi_handle_scope_mismatch;
        }
        let popped = self.scopes.pop().expect("checked");
        self.handles.truncate(popped.start_slot);
        napi_status::napi_ok
    }

    pub fn create_ref(&mut self, value: Value, initial_refcount: u32) -> napi_ref {
        let id = self.next_ref_id;
        self.next_ref_id += 1;
        let guard = if initial_refcount > 0 {
            Some(self.ctx.pin(value))
        } else {
            None
        };
        self.refs.insert(
            id,
            RefState {
                value,
                refcount: initial_refcount,
                guard,
            },
        );
        id as napi_ref
    }

    /// Executa trabalhos assíncronos pendentes e callbacks de `ThreadsafeFunction`.
    pub fn pump_async(&mut self) {
        let env_ptr: napi_env = self as *mut NapiEnv;
        while let Ok(id) = self.completed_async_rx.try_recv() {
            if let Some(mut work) = self.async_works.remove(&id) {
                let status = if work.cancelled {
                    napi_status::napi_cancelled
                } else {
                    napi_status::napi_ok
                };
                if let Some(complete) = work.complete {
                    // SAFETY: `env_ptr` e `work.data` vêm do chamador C registrado em `napi_create_async_work`.
                    unsafe { complete(env_ptr, status, work.data) };
                }
                work.completed = true;
            }
        }
        let tsfn_ids: Vec<usize> = self.tsfns.keys().copied().collect();
        for id in tsfn_ids {
            let items: Vec<usize> = if let Some(tsfn) = self.tsfns.get(&id) {
                tsfn.queue.lock().expect("tsfn queue").drain(..).collect()
            } else {
                Vec::new()
            };
            if items.is_empty() {
                continue;
            }
            if let Some(tsfn) = self.tsfns.get(&id) {
                let call_js = tsfn.call_js;
                let js_cb = tsfn.js_callback;
                let ctx_ptr = tsfn.context;
                let cb_handle = if !js_cb.is_undefined() {
                    self.make_handle(js_cb)
                } else {
                    std::ptr::null_mut()
                };
                for data_addr in items {
                    if let Some(f) = call_js {
                        // SAFETY: `env_ptr`, `cb_handle`, `ctx_ptr` e `data_addr` pertencem ao ciclo de vida da TSFN.
                        unsafe { f(env_ptr, cb_handle, ctx_ptr, data_addr as *mut c_void) };
                    }
                }
            }
        }
    }
}

impl Drop for NapiEnv {
    fn drop(&mut self) {
        let env_ptr: napi_env = self as *mut NapiEnv;
        for (_, (_, fin)) in self.wraps.drain() {
            if let Some(cb) = fin.finalize_cb {
                // SAFETY: finalizer registrado em `napi_wrap` é chamado uma única vez no teardown.
                unsafe { cb(env_ptr, fin.data, fin.hint) };
            }
        }
        for fin in self.finalizers.drain(..) {
            if let Some(cb) = fin.finalize_cb {
                // SAFETY: finalizer registrado em `napi_add_finalizer` é chamado uma única vez no teardown.
                unsafe { cb(env_ptr, fin.data, fin.hint) };
            }
        }
        if let Some((data, Some(fin))) = self.instance_data.take() {
            if let Some(cb) = fin.finalize_cb {
                // SAFETY: finalizer de `instance_data` é chamado uma única vez no teardown.
                unsafe { cb(env_ptr, data, fin.hint) };
            }
        }
        for (_, tsfn) in self.tsfns.drain() {
            if let Some(cb) = tsfn.finalize_cb {
                // SAFETY: finalizer da ThreadsafeFunction é chamado no teardown.
                unsafe { cb(env_ptr, tsfn.finalize_data, tsfn.context) };
            }
        }
    }
}
