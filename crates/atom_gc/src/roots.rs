use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use atom_value::Value;

/// Conjunto explícito de raízes do GC.
///
/// Guarda raízes permanentes (`pin`) e os frames de `HandleScope` ativos. O
/// clone compartilha o mesmo conjunto via `Rc`; um `HandleScope` registra seu
/// frame e o remove ao ser destruído.
#[derive(Clone)]
pub struct RootSet {
    inner: Rc<RefCell<RootsInner>>,
}

struct RootsInner {
    roots: Vec<Option<Value>>,
    free_roots: Vec<usize>,
    scopes: Vec<(u64, Weak<RefCell<Vec<Value>>>)>,
    next_scope_id: u64,
}

impl RootSet {
    /// Cria um conjunto de raízes vazio.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(RootsInner {
                roots: Vec::new(),
                free_roots: Vec::new(),
                scopes: Vec::new(),
                next_scope_id: 1,
            })),
        }
    }

    /// Fixa um `Value` como raiz permanente até o `RootGuard` ser destruído.
    pub fn pin(&self, value: Value) -> RootGuard {
        let mut inner = self.inner.borrow_mut();
        let index = if let Some(index) = inner.free_roots.pop() {
            inner.roots[index] = Some(value);
            index
        } else {
            let index = inner.roots.len();
            inner.roots.push(Some(value));
            index
        };
        RootGuard {
            roots: self.clone(),
            index,
        }
    }

    /// Cria um escopo de handles registrado neste conjunto de raízes.
    pub fn handle_scope(&self) -> HandleScope {
        let mut inner = self.inner.borrow_mut();
        let id = inner.next_scope_id;
        inner.next_scope_id += 1;
        let frame = Rc::new(RefCell::new(Vec::new()));
        inner.scopes.push((id, Rc::downgrade(&frame)));
        HandleScope {
            roots: self.clone(),
            frame,
            id,
        }
    }

    /// Número de raízes permanentes ocupadas (para diagnóstico/testes).
    pub fn pinned_count(&self) -> usize {
        self.inner
            .borrow()
            .roots
            .iter()
            .filter(|root| root.is_some())
            .count()
    }

    /// Fotografia dos valores enraizados no momento da coleta.
    pub(crate) fn values(&self) -> Vec<Value> {
        let inner = self.inner.borrow();
        let mut values = Vec::new();
        for root in inner.roots.iter().flatten() {
            values.push(*root);
        }
        for (_, scope) in &inner.scopes {
            if let Some(frame) = scope.upgrade() {
                values.extend(frame.borrow().iter().copied());
            }
        }
        values
    }

    fn release_root(&self, index: usize) {
        let mut inner = self.inner.borrow_mut();
        if index < inner.roots.len() && inner.roots[index].is_some() {
            inner.roots[index] = None;
            inner.free_roots.push(index);
        }
    }

    fn release_scope(&self, id: u64) {
        let mut inner = self.inner.borrow_mut();
        inner.scopes.retain(|(scope_id, _)| *scope_id != id);
    }
}

impl Default for RootSet {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for RootSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RootSet")
            .field("pinned", &self.pinned_count())
            .finish()
    }
}

/// Raiz permanente devolvida por [`RootSet::pin`].
///
/// Ao ser destruído, o slot é liberado; se o valor não estiver em outro
/// handle/raiz, a próxima coleta pode liberar a célula.
pub struct RootGuard {
    roots: RootSet,
    index: usize,
}

impl RootGuard {
    /// Valor mantido enraizado.
    pub fn value(&self) -> Value {
        self.roots.inner.borrow().roots[self.index].expect("raiz ocupada")
    }
}

impl Drop for RootGuard {
    fn drop(&mut self) {
        self.roots.release_root(self.index);
    }
}

impl fmt::Debug for RootGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RootGuard").field(&self.value()).finish()
    }
}

/// Escopo de handles: todos os handles criados aqui são raízes do GC e não
/// podem escapar do tempo de vida do escopo (o tipo `Handle<'scope>` empresta
/// o escopo).
pub struct HandleScope {
    roots: RootSet,
    frame: Rc<RefCell<Vec<Value>>>,
    id: u64,
}

impl HandleScope {
    /// Cria um handle para `value` dentro deste escopo.
    pub fn handle(&self, value: Value) -> Handle<'_> {
        let mut frame = self.frame.borrow_mut();
        let index = frame.len();
        frame.push(value);
        Handle {
            frame: &self.frame,
            index,
        }
    }

    /// Número de handles criados neste escopo.
    pub fn len(&self) -> usize {
        self.frame.borrow().len()
    }

    /// Retorna `true` se o escopo ainda não tem handles.
    pub fn is_empty(&self) -> bool {
        self.frame.borrow().is_empty()
    }
}

impl Drop for HandleScope {
    fn drop(&mut self) {
        self.roots.release_scope(self.id);
    }
}

impl fmt::Debug for HandleScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HandleScope")
            .field("handles", &self.len())
            .finish()
    }
}

/// Handle enraizado que empresta o `HandleScope` que o criou.
#[derive(Clone, Copy)]
pub struct Handle<'scope> {
    frame: &'scope RefCell<Vec<Value>>,
    index: usize,
}

impl Handle<'_> {
    /// Lê o valor guardado no handle.
    pub fn get(&self) -> Value {
        self.frame.borrow()[self.index]
    }
}

impl From<Handle<'_>> for Value {
    fn from(handle: Handle<'_>) -> Self {
        handle.get()
    }
}

impl fmt::Debug for Handle<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Handle").field(&self.get()).finish()
    }
}
