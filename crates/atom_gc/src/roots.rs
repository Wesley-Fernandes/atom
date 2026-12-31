use std::cell::{RefCell, UnsafeCell};
use std::fmt;
use std::rc::{Rc, Weak};

use atom_value::Value;

use crate::cell::Relocator;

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
    arrays: Vec<(u64, Weak<RefCell<Vec<Value>>>)>,
    next_array_id: u64,
    /// Buffers de slots com endereço estável (`SlotArray`): ponteiro, tamanho
    /// e id de liberação. O GC lê os valores diretamente destes buffers.
    buffers: Vec<(u64, *const Value, usize)>,
    next_buffer_id: u64,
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
                arrays: Vec::new(),
                next_array_id: 1,
                buffers: Vec::new(),
                next_buffer_id: 1,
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

    /// Registra um vetor mutável de slots como raiz do GC (usado pelos frames
    /// do interpretador). O vetor só permanece raiz enquanto o [`RootArray`]
    /// devolvido estiver vivo; a escrita em cada slot é feita pelo próprio
    /// `RootArray`, sem ponteiro para o interior do vetor.
    pub fn rooted_array(&self, len: usize, fill: Value) -> RootArray {
        let slots = Rc::new(RefCell::new(vec![fill; len]));
        let mut inner = self.inner.borrow_mut();
        let id = inner.next_array_id;
        inner.next_array_id += 1;
        inner.arrays.push((id, Rc::downgrade(&slots)));
        RootArray {
            roots: self.clone(),
            slots,
            id,
        }
    }

    /// Cria um vetor de slots com endereço estável e acesso sem `RefCell`
    /// (`SlotArray`), registrado como raiz até ser destruído.
    pub fn slot_array(&self, len: usize, fill: Value) -> SlotArray {
        let slots: Box<[Value]> = vec![fill; len].into_boxed_slice();
        let ptr = slots.as_ptr();
        let mut inner = self.inner.borrow_mut();
        let id = inner.next_buffer_id;
        inner.next_buffer_id += 1;
        inner.buffers.push((id, ptr, len));
        SlotArray {
            roots: self.clone(),
            slots: UnsafeCell::new(slots),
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
        for (_, array) in &inner.arrays {
            if let Some(slots) = array.upgrade() {
                values.extend(slots.borrow().iter().copied());
            }
        }
        for &(_, ptr, len) in &inner.buffers {
            // SAFETY: o ponteiro foi criado de um `Box<[Value]>` vivo no
            // `SlotArray` registrado; a coleta só ocorre enquanto o
            // interpretador não está mutando o buffer (escritas são pontuais
            // e não alocam). O buffer é removido em `release_buffer` antes de
            // ser liberado.
            let slots = unsafe { std::slice::from_raw_parts(ptr, len) };
            values.extend_from_slice(slots);
        }
        values
    }

    /// Reescreve todos os slots de raiz com o mapa de realocação.
    pub(crate) fn rewrite_values(&self, relocator: &Relocator) {
        let mut inner = self.inner.borrow_mut();
        for root in inner.roots.iter_mut().flatten() {
            *root = relocator.resolve_value(*root);
        }
        for (_, scope) in &inner.scopes {
            if let Some(frame) = scope.upgrade() {
                let mut frame = frame.borrow_mut();
                for slot in frame.iter_mut() {
                    *slot = relocator.resolve_value(*slot);
                }
            }
        }
        for (_, array) in &inner.arrays {
            if let Some(slots) = array.upgrade() {
                let mut slots = slots.borrow_mut();
                for slot in slots.iter_mut() {
                    *slot = relocator.resolve_value(*slot);
                }
            }
        }
        for &mut (_, ptr, len) in inner.buffers.iter_mut() {
            // SAFETY: mesmo contrato de `values()`: o buffer pertence ao
            // `SlotArray` vivo e a realocação acontece entre escritas.
            let slots = unsafe { std::slice::from_raw_parts_mut(ptr as *mut Value, len) };
            for slot in slots.iter_mut() {
                *slot = relocator.resolve_value(*slot);
            }
        }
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

    fn release_array(&self, id: u64) {
        let mut inner = self.inner.borrow_mut();
        inner.arrays.retain(|(array_id, _)| *array_id != id);
    }

    fn release_buffer(&self, id: u64) {
        let mut inner = self.inner.borrow_mut();
        inner.buffers.retain(|(buffer_id, _, _)| *buffer_id != id);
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

/// Vetor de slots enraizado no `RootSet` (frame do `VmStack`).
///
/// Todos os valores do vetor são raízes do GC enquanto este guarda existir.
/// O acesso é sempre por índice, sem emprestar o vetor interno para fora.
pub struct RootArray {
    roots: RootSet,
    slots: Rc<RefCell<Vec<Value>>>,
    id: u64,
}

impl RootArray {
    /// Quantidade de slots do vetor.
    pub fn len(&self) -> usize {
        self.slots.borrow().len()
    }

    /// Retorna `true` se o vetor não tem slots.
    pub fn is_empty(&self) -> bool {
        self.slots.borrow().is_empty()
    }

    /// Lê o slot no índice dado.
    pub fn get(&self, index: usize) -> Option<Value> {
        self.slots.borrow().get(index).copied()
    }

    /// Escreve o slot no índice dado; retorna `false` se o índice não existe.
    pub fn set(&self, index: usize, value: Value) -> bool {
        let mut slots = self.slots.borrow_mut();
        if let Some(slot) = slots.get_mut(index) {
            *slot = value;
            true
        } else {
            false
        }
    }

    /// Preenche todos os slots com o valor dado.
    pub fn fill(&self, value: Value) {
        self.slots.borrow_mut().fill(value);
    }
}

impl Drop for RootArray {
    fn drop(&mut self) {
        self.roots.release_array(self.id);
    }
}

impl fmt::Debug for RootArray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RootArray")
            .field("len", &self.len())
            .finish()
    }
}

/// Vetor de slots enraizado com acesso direto (sem `Rc<RefCell>` por slot),
/// usado pelos frames do interpretador (A.4).
///
/// O `Box<[Value]>` tem endereço estável; o `RootSet` guarda um ponteiro para
/// ele e o GC lê os slots durante a coleta. Todas as escritas acontecem em
/// pontos que não alocam no heap, então nunca há coleta no meio de uma
/// mutação do buffer.
pub struct SlotArray {
    roots: RootSet,
    slots: UnsafeCell<Box<[Value]>>,
    id: u64,
}

impl SlotArray {
    /// Quantidade de slots do vetor.
    pub fn len(&self) -> usize {
        // SAFETY: `slots` só é mutado por `set`/`fill` (não alocam) e o
        // `SlotArray` é dono exclusivo do box; nunca há `&mut` vivo aqui.
        let slots = unsafe { &*self.slots.get() };
        slots.len()
    }

    /// Retorna `true` se o vetor não tem slots.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lê o slot no índice dado.
    #[inline]
    pub fn get(&self, index: usize) -> Option<Value> {
        // SAFETY: ver `len`; `get` devolve cópia e não aloca.
        let slots = unsafe { &*self.slots.get() };
        slots.get(index).copied()
    }

    /// Escreve o slot no índice dado; retorna `false` se o índice não existe.
    #[inline]
    pub fn set(&self, index: usize, value: Value) -> bool {
        // SAFETY: ver `len`; a escrita é pontual e não aloca no heap.
        let slots = unsafe { &mut *self.slots.get() };
        if let Some(slot) = slots.get_mut(index) {
            *slot = value;
            true
        } else {
            false
        }
    }

    /// Preenche todos os slots com o valor dado.
    pub fn fill(&self, value: Value) {
        // SAFETY: ver `len`; `fill` não aloca no heap.
        let slots = unsafe { &mut *self.slots.get() };
        slots.fill(value);
    }
}

impl Drop for SlotArray {
    fn drop(&mut self) {
        self.roots.release_buffer(self.id);
    }
}

impl fmt::Debug for SlotArray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlotArray")
            .field("len", &self.len())
            .finish()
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
