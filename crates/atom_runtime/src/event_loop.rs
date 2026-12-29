use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use atom_vm::{RootGuard, Value, VmContext, VmError};

/// Fases do event loop seguindo a ordem do Node.js.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopPhase {
    Timers,
    PendingCallbacks,
    IdlePrepare,
    Poll,
    Check,
    CloseCallbacks,
}

pub(crate) struct TimerEntry {
    pub deadline: Instant,
    pub id: u64,
    pub interval: Option<Duration>,
    pub callback: Value,
    pub args: Vec<Value>,
    pub guards: Vec<RootGuard>,
}

impl PartialEq for TimerEntry {
    fn eq(&self, other: &Self) -> bool {
        self.deadline == other.deadline && self.id == other.id
    }
}
impl Eq for TimerEntry {}
impl PartialOrd for TimerEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for TimerEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.deadline
            .cmp(&other.deadline)
            .then_with(|| self.id.cmp(&other.id))
    }
}

pub(crate) struct ImmediateEntry {
    pub id: u64,
    pub callback: Value,
    pub args: Vec<Value>,
    #[allow(dead_code)]
    pub guards: Vec<RootGuard>,
}

pub(crate) struct NextTickEntry {
    pub callback: Value,
    pub args: Vec<Value>,
    #[allow(dead_code)]
    pub guards: Vec<RootGuard>,
}

/// Tarefa executada no threadpool do runtime.
type PoolJob = Box<dyn FnOnce() + Send + 'static>;

/// Threadpool simples baseado em workers `std::thread`.
pub struct ThreadPool {
    sender: mpsc::Sender<PoolJob>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl ThreadPool {
    pub fn new(size: usize) -> Self {
        let count = size.max(1);
        let (sender, receiver) = mpsc::channel::<PoolJob>();
        let rx = Arc::new(Mutex::new(receiver));
        let mut workers = Vec::with_capacity(count);
        for _ in 0..count {
            let rx_clone = Arc::clone(&rx);
            workers.push(thread::spawn(move || {
                loop {
                    let job = {
                        let guard = rx_clone.lock().expect("threadpool lock");
                        guard.recv()
                    };
                    match job {
                        Ok(task) => task(),
                        Err(_) => break,
                    }
                }
            }));
        }
        Self { sender, workers }
    }

    pub fn spawn<F>(&self, task: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let _ = self.sender.send(Box::new(task));
    }
}

impl Drop for ThreadPool {
    fn drop(&mut self) {
        // Substitui o sender para fechar o canal e aguarda os workers.
        let (dummy_tx, _) = mpsc::channel();
        self.sender = dummy_tx;
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

/// Callback executável pelo event loop no contexto da VM.
pub type LoopCallback = Box<dyn FnOnce(&mut VmContext) -> Result<(), VmError>>;

/// Resultado de tarefa concluída no threadpool, entregue na fase `Poll`.
pub type PoolCompletion = Box<dyn FnOnce(&mut VmContext) -> Result<(), VmError> + Send>;

/// Event loop com fases compatíveis com o Node.js e threadpool integrado.
pub struct EventLoop {
    pub(crate) next_id: u64,
    pub(crate) next_ticks: VecDeque<NextTickEntry>,
    pub(crate) timers: BinaryHeap<Reverse<TimerEntry>>,
    pub(crate) cancelled_timers: HashSet<u64>,
    pub(crate) pending_callbacks: VecDeque<LoopCallback>,
    pub(crate) immediates: VecDeque<ImmediateEntry>,
    pub(crate) cancelled_immediates: HashSet<u64>,
    pub(crate) close_callbacks: VecDeque<LoopCallback>,
    pub(crate) pool: ThreadPool,
    pub(crate) pool_tx: mpsc::Sender<PoolCompletion>,
    pub(crate) pool_rx: mpsc::Receiver<PoolCompletion>,
    pub(crate) active_pool_tasks: usize,
    pub(crate) io_poll: Option<Value>,
    io_poll_guard: Option<RootGuard>,
    io_active: bool,
    /// Instante do último tick em que o poll de I/O processou dados.
    last_io_work: Option<Instant>,
    pub phase_trace: Vec<LoopPhase>,
}

/// Por quanto tempo o loop cede a CPU em vez de dormir depois de processar I/O.
const IO_SPIN_WINDOW: Duration = Duration::from_millis(2);

impl EventLoop {
    pub fn new() -> Self {
        Self::with_pool_size(4)
    }

    pub fn with_pool_size(pool_size: usize) -> Self {
        let (pool_tx, pool_rx) = mpsc::channel();
        Self {
            next_id: 1,
            next_ticks: VecDeque::new(),
            timers: BinaryHeap::new(),
            cancelled_timers: HashSet::new(),
            pending_callbacks: VecDeque::new(),
            immediates: VecDeque::new(),
            cancelled_immediates: HashSet::new(),
            close_callbacks: VecDeque::new(),
            pool: ThreadPool::new(pool_size),
            pool_tx,
            pool_rx,
            active_pool_tasks: 0,
            io_poll: None,
            io_poll_guard: None,
            io_active: false,
            last_io_work: None,
            phase_trace: Vec::new(),
        }
    }

    /// Registra a função JS que faz polling de I/O (accept, leitura e escrita
    /// não bloqueantes). Ela retorna `true` enquanto houver handles ativos.
    pub fn set_io_poll(&mut self, ctx: &mut VmContext, global_name: &str) -> Result<(), VmError> {
        self.io_active = false;
        let func = ctx.get_global(global_name)?;
        if func.is_undefined() {
            self.io_poll = None;
            self.io_poll_guard = None;
        } else {
            let guard = ctx.pin(func);
            self.io_poll = Some(func);
            self.io_poll_guard = Some(guard);
        }
        Ok(())
    }

    /// Executa um passo de polling de I/O e devolve se ainda há handles ativos.
    pub fn poll_io(&mut self, ctx: &mut VmContext) -> Result<bool, VmError> {
        let Some(func) = self.io_poll else {
            return Ok(false);
        };
        let timeout = if self.io_active {
            self.io_wait_timeout()
        } else {
            0
        };
        let global = ctx.global();
        let result = ctx.call(func, global, &[Value::from_i32(timeout)])?;
        let active = result.as_bool().unwrap_or(false);
        self.io_active = active;
        Ok(active)
    }

    fn io_wait_timeout(&mut self) -> i32 {
        if !self.next_ticks.is_empty()
            || !self.pending_callbacks.is_empty()
            || self.has_live_immediates()
            || !self.close_callbacks.is_empty()
        {
            return 0;
        }
        let mut wait = if self.active_pool_tasks > 0 { 5 } else { 50 };
        if let Some(Reverse(timer)) = self.timers.peek() {
            let remaining = timer.deadline.saturating_duration_since(Instant::now());
            wait = wait.min(remaining.as_millis().min(i32::MAX as u128) as i32);
        }
        wait
    }

    /// Consome o contador de trabalho de I/O do último `poll_io`.
    fn take_io_work(&mut self, ctx: &mut VmContext) -> bool {
        if self.io_poll.is_none() {
            return false;
        }
        let worked = ctx
            .get_global("__atom_io_work")
            .ok()
            .and_then(|value| value.as_f64().ok())
            .is_some_and(|count| count > 0.0);
        if worked {
            let _ = ctx.set_global("__atom_io_work", Value::from_i32(0));
        }
        worked
    }

    pub fn enqueue_next_tick(&mut self, callback: Value, args: Vec<Value>) {
        self.next_ticks.push_back(NextTickEntry {
            callback,
            args,
            guards: Vec::new(),
        });
    }

    pub fn schedule_timer(
        &mut self,
        delay: Duration,
        interval: Option<Duration>,
        callback: Value,
        args: Vec<Value>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let deadline = Instant::now() + delay;
        self.timers.push(Reverse(TimerEntry {
            deadline,
            id,
            interval,
            callback,
            args,
            guards: Vec::new(),
        }));
        id
    }

    pub fn cancel_timer(&mut self, id: u64) {
        self.cancelled_timers.insert(id);
    }

    pub fn schedule_immediate(&mut self, callback: Value, args: Vec<Value>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.immediates.push_back(ImmediateEntry {
            id,
            callback,
            args,
            guards: Vec::new(),
        });
        id
    }

    pub fn cancel_immediate(&mut self, id: u64) {
        self.cancelled_immediates.insert(id);
    }

    pub fn push_pending_callback<F>(&mut self, f: F)
    where
        F: FnOnce(&mut VmContext) -> Result<(), VmError> + 'static,
    {
        self.pending_callbacks.push_back(Box::new(f));
    }

    pub fn push_close_callback<F>(&mut self, f: F)
    where
        F: FnOnce(&mut VmContext) -> Result<(), VmError> + 'static,
    {
        self.close_callbacks.push_back(Box::new(f));
    }

    /// Agenda uma tarefa bloqueante no threadpool cuja conclusão roda na fase `Poll`.
    pub fn spawn_pool_task<T, W, C>(&mut self, work: W, on_complete: C)
    where
        T: Send + 'static,
        W: FnOnce() -> T + Send + 'static,
        C: FnOnce(&mut VmContext, T) -> Result<(), VmError> + Send + 'static,
    {
        self.active_pool_tasks += 1;
        let tx = self.pool_tx.clone();
        self.pool.spawn(move || {
            let res = work();
            let _ = tx.send(Box::new(move |ctx| on_complete(ctx, res)));
        });
    }

    pub fn drain_next_ticks_and_microtasks(&mut self, ctx: &mut VmContext) -> Result<(), VmError> {
        loop {
            crate::timers::flush_js_queues(self);
            let mut did_work = false;
            while let Some(entry) = self.next_ticks.pop_front() {
                did_work = true;
                let _g = ctx.pin(entry.callback);
                let global = ctx.global();
                ctx.call(entry.callback, global, &entry.args)?;
                crate::timers::flush_js_queues(self);
            }
            ctx.drain_microtasks()?;
            crate::timers::flush_js_queues(self);
            if self.next_ticks.is_empty() {
                break;
            }
            if !did_work {
                break;
            }
        }
        Ok(())
    }

    fn has_live_timers(&mut self) -> bool {
        while let Some(Reverse(top)) = self.timers.peek() {
            if self.cancelled_timers.contains(&top.id) {
                let id = top.id;
                self.timers.pop();
                self.cancelled_timers.remove(&id);
            } else {
                return true;
            }
        }
        false
    }

    fn has_live_immediates(&mut self) -> bool {
        while let Some(front) = self.immediates.front() {
            if self.cancelled_immediates.contains(&front.id) {
                let id = front.id;
                self.immediates.pop_front();
                self.cancelled_immediates.remove(&id);
            } else {
                return true;
            }
        }
        false
    }

    pub fn is_idle(&mut self) -> bool {
        self.next_ticks.is_empty()
            && !self.has_live_timers()
            && self.pending_callbacks.is_empty()
            && !self.has_live_immediates()
            && self.close_callbacks.is_empty()
            && self.active_pool_tasks == 0
    }

    /// Executa o event loop até todas as filas, tarefas do threadpool e
    /// handles de I/O terminarem.
    pub fn run(&mut self, ctx: &mut VmContext) -> Result<(), VmError> {
        self.drain_next_ticks_and_microtasks(ctx)?;
        loop {
            let io_active = self.poll_io(ctx)?;
            if self.take_io_work(ctx) {
                self.last_io_work = Some(Instant::now());
            }
            self.drain_next_ticks_and_microtasks(ctx)?;
            if self.is_idle() && !io_active {
                break;
            }
            // 1. Timers
            self.phase_trace.push(LoopPhase::Timers);
            let now = Instant::now();
            while let Some(Reverse(top)) = self.timers.peek() {
                if self.cancelled_timers.remove(&top.id) {
                    self.timers.pop();
                    continue;
                }
                if top.deadline > now {
                    break;
                }
                let entry = self.timers.pop().expect("peeked").0;
                let global = ctx.global();
                ctx.call(entry.callback, global, &entry.args)?;
                if let Some(interval) = entry.interval {
                    if !self.cancelled_timers.contains(&entry.id) {
                        self.timers.push(Reverse(TimerEntry {
                            deadline: Instant::now() + interval,
                            id: entry.id,
                            interval: Some(interval),
                            callback: entry.callback,
                            args: entry.args,
                            guards: entry.guards,
                        }));
                    }
                }
                self.drain_next_ticks_and_microtasks(ctx)?;
            }

            // 2. Pending callbacks
            self.phase_trace.push(LoopPhase::PendingCallbacks);
            let pending_count = self.pending_callbacks.len();
            for _ in 0..pending_count {
                if let Some(cb) = self.pending_callbacks.pop_front() {
                    cb(ctx)?;
                    self.drain_next_ticks_and_microtasks(ctx)?;
                }
            }

            // 3. Idle, prepare
            self.phase_trace.push(LoopPhase::IdlePrepare);

            // 4. Poll
            self.phase_trace.push(LoopPhase::Poll);
            while let Ok(done) = self.pool_rx.try_recv() {
                self.active_pool_tasks = self.active_pool_tasks.saturating_sub(1);
                done(ctx)?;
                self.drain_next_ticks_and_microtasks(ctx)?;
            }
            if !self.has_live_immediates()
                && self.pending_callbacks.is_empty()
                && self.close_callbacks.is_empty()
            {
                let io_cap = if io_active {
                    Some(Duration::from_millis(1))
                } else {
                    None
                };
                // Depois de processar I/O, dormir custa ~11-15 ms no Windows
                // (resolucao do timer). Ceder a CPU por um instante permite
                // pegar a proxima requisicao do keep-alive sem esperar o tick.
                let spinning = self
                    .last_io_work
                    .is_some_and(|at| at.elapsed() < IO_SPIN_WINDOW);
                if spinning {
                    while let Ok(done) = self.pool_rx.try_recv() {
                        self.active_pool_tasks = self.active_pool_tasks.saturating_sub(1);
                        done(ctx)?;
                        self.drain_next_ticks_and_microtasks(ctx)?;
                    }
                    thread::yield_now();
                } else if self.active_pool_tasks > 0 {
                    let mut wait = self
                        .timers
                        .peek()
                        .map(|Reverse(t)| t.deadline.saturating_duration_since(Instant::now()))
                        .unwrap_or(Duration::from_millis(50));
                    if let Some(cap) = io_cap {
                        wait = wait.min(cap);
                    }
                    if let Ok(done) = self.pool_rx.recv_timeout(wait) {
                        self.active_pool_tasks = self.active_pool_tasks.saturating_sub(1);
                        done(ctx)?;
                        self.drain_next_ticks_and_microtasks(ctx)?;
                    }
                } else if let Some(Reverse(next_timer)) = self.timers.peek() {
                    let now = Instant::now();
                    if next_timer.deadline > now {
                        let mut wait = next_timer.deadline - now;
                        if let Some(cap) = io_cap {
                            wait = wait.min(cap);
                        }
                        thread::sleep(wait);
                    }
                } else if io_active {
                    thread::sleep(Duration::from_millis(1));
                }
            }

            // 5. Check (setImmediate)
            self.phase_trace.push(LoopPhase::Check);
            let imm_count = self.immediates.len();
            for _ in 0..imm_count {
                let Some(entry) = self.immediates.pop_front() else {
                    break;
                };
                if self.cancelled_immediates.remove(&entry.id) {
                    continue;
                }
                let global = ctx.global();
                let _g = ctx.pin(entry.callback);
                ctx.call(entry.callback, global, &entry.args)?;
                self.drain_next_ticks_and_microtasks(ctx)?;
            }

            // 6. Close callbacks
            self.phase_trace.push(LoopPhase::CloseCallbacks);
            let close_count = self.close_callbacks.len();
            for _ in 0..close_count {
                if let Some(cb) = self.close_callbacks.pop_front() {
                    cb(ctx)?;
                    self.drain_next_ticks_and_microtasks(ctx)?;
                }
            }
        }
        Ok(())
    }
}

impl Default for EventLoop {
    fn default() -> Self {
        Self::new()
    }
}
