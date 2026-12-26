use std::cell::RefCell;
use std::time::Duration;

use atom_vm::{
    BuiltinHost, HostError, PropertyDescriptor, PropertyKey, RootGuard, Value, VmContext, VmError,
};

use crate::event_loop::EventLoop;

type QueuedTimer = (
    Duration,
    Option<Duration>,
    Value,
    Vec<Value>,
    u64,
    Vec<RootGuard>,
);

struct PendingTimer {
    id: u64,
    callback: Value,
    args: Vec<Value>,
    guards: Vec<RootGuard>,
}

#[derive(Default)]
struct SharedQueues {
    next_id: u64,
    next_ticks: Vec<PendingTimer>,
    timers: Vec<QueuedTimer>,
    cancelled_timers: Vec<u64>,
    immediates: Vec<PendingTimer>,
    cancelled_immediates: Vec<u64>,
}

/// Fixa o callback e os argumentos extra no conjunto de raízes do GC.
fn pin_callback(
    host: &dyn BuiltinHost,
    callback: Value,
    args: &[Value],
) -> Vec<RootGuard> {
    let roots = host.roots();
    let mut guards = Vec::with_capacity(args.len() + 1);
    guards.push(roots.pin(callback));
    for arg in args {
        guards.push(roots.pin(*arg));
    }
    guards
}

thread_local! {
    static QUEUES: RefCell<SharedQueues> = RefCell::new(SharedQueues {
        next_id: 1,
        ..Default::default()
    });
}

/// Instala `setTimeout`, `clearTimeout`, `setInterval`, `clearInterval`,
/// `setImmediate`, `clearImmediate`, `queueMicrotask` e `process.nextTick`.
pub fn install_timers(ctx: &mut VmContext) -> Result<(), VmError> {
    QUEUES.with(|q| {
        let mut q = q.borrow_mut();
        *q = SharedQueues {
            next_id: 1000,
            ..Default::default()
        };
    });

    ctx.register_global_fn("setTimeout", 1, js_set_timeout)?;
    ctx.register_global_fn("clearTimeout", 1, js_clear_timeout)?;
    ctx.register_global_fn("setInterval", 1, js_set_interval)?;
    ctx.register_global_fn("clearInterval", 1, js_clear_timeout)?;
    ctx.register_global_fn("setImmediate", 1, js_set_immediate)?;
    ctx.register_global_fn("clearImmediate", 1, js_clear_immediate)?;
    ctx.register_global_fn("queueMicrotask", 1, js_queue_microtask)?;

    let obj_proto = ctx.host().intrinsics().object_proto;
    let proc_obj = ctx.host_mut().alloc_object(obj_proto)?;
    let _pg = ctx.pin(proc_obj);
    let next_tick_fn = ctx
        .host_mut()
        .register_native("nextTick", 1, false, js_next_tick)?;
    let _ng = ctx.pin(next_tick_fn);
    ctx.host_mut().define_own_property(
        proc_obj,
        &PropertyKey::from_utf8("nextTick"),
        PropertyDescriptor {
            value: Some(next_tick_fn),
            writable: Some(true),
            enumerable: Some(true),
            configurable: Some(true),
            ..Default::default()
        },
    )?;
    ctx.set_global("process", proc_obj)?;
    Ok(())
}

/// Transfere callbacks agendados por JS para o [`EventLoop`].
pub fn flush_js_queues(ev: &mut EventLoop) {
    QUEUES.with(|q| {
        let mut q = q.borrow_mut();
        for pending in q.next_ticks.drain(..) {
            ev.next_ticks.push_back(crate::event_loop::NextTickEntry {
                callback: pending.callback,
                args: pending.args,
                guards: pending.guards,
            });
        }
        for (delay, interval, cb, args, id, guards) in q.timers.drain(..) {
            let deadline = std::time::Instant::now() + delay;
            ev.timers
                .push(std::cmp::Reverse(crate::event_loop::TimerEntry {
                    deadline,
                    id,
                    interval,
                    callback: cb,
                    args,
                    guards,
                }));
        }
        for id in q.cancelled_timers.drain(..) {
            ev.cancel_timer(id);
        }
        for pending in q.immediates.drain(..) {
            ev.immediates.push_back(crate::event_loop::ImmediateEntry {
                id: pending.id,
                callback: pending.callback,
                args: pending.args,
                guards: pending.guards,
            });
        }
        for id in q.cancelled_immediates.drain(..) {
            ev.cancel_immediate(id);
        }
    });
}

/// Executa o `EventLoop` drenando continuamente as filas agendadas por JS.
pub fn run_event_loop(ev: &mut EventLoop, ctx: &mut VmContext) -> Result<(), VmError> {
    loop {
        flush_js_queues(ev);
        if ev.is_idle() && !ev.poll_io(ctx)? {
            break;
        }
        ev.run(ctx)?;
    }
    Ok(())
}

fn require_cb(host: &dyn BuiltinHost, args: &[Value]) -> Result<Value, HostError> {
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !host.is_callable(cb) {
        return Err(HostError::TypeError(
            "Callback must be a function".to_string(),
        ));
    }
    Ok(cb)
}

fn js_next_tick(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = require_cb(host, args)?;
    let extra = if args.len() > 1 {
        args[1..].to_vec()
    } else {
        Vec::new()
    };
    let guards = pin_callback(host, cb, &extra);
    QUEUES.with(|q| {
        q.borrow_mut().next_ticks.push(PendingTimer {
            id: 0,
            callback: cb,
            args: extra,
            guards,
        })
    });
    Ok(Value::UNDEFINED)
}

fn js_queue_microtask(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = require_cb(host, args)?;
    host.enqueue_microtask(cb, Vec::new())?;
    Ok(Value::UNDEFINED)
}

fn parse_delay(host: &mut dyn BuiltinHost, args: &[Value]) -> Result<Duration, HostError> {
    let ms = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => host.to_number(v)?,
        _ => 0.0,
    };
    let clamped = if ms.is_nan() || ms < 0.0 { 0.0 } else { ms };
    Ok(Duration::from_millis(clamped as u64))
}

fn js_set_timeout(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = require_cb(host, args)?;
    let delay = parse_delay(host, args)?;
    let extra = if args.len() > 2 {
        args[2..].to_vec()
    } else {
        Vec::new()
    };
    let guards = pin_callback(host, cb, &extra);
    let id = QUEUES.with(|q| {
        let mut q = q.borrow_mut();
        let id = q.next_id;
        q.next_id += 1;
        q.timers.push((delay, None, cb, extra, id, guards));
        id
    });
    Ok(Value::from_f64(id as f64))
}

fn js_set_interval(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = require_cb(host, args)?;
    let interval = parse_delay(host, args)?.max(Duration::from_millis(1));
    let extra = if args.len() > 2 {
        args[2..].to_vec()
    } else {
        Vec::new()
    };
    let guards = pin_callback(host, cb, &extra);
    let id = QUEUES.with(|q| {
        let mut q = q.borrow_mut();
        let id = q.next_id;
        q.next_id += 1;
        q.timers
            .push((interval, Some(interval), cb, extra, id, guards));
        id
    });
    Ok(Value::from_f64(id as f64))
}

fn js_clear_timeout(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let id = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))? as u64;
    QUEUES.with(|q| q.borrow_mut().cancelled_timers.push(id));
    Ok(Value::UNDEFINED)
}

fn js_set_immediate(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let cb = require_cb(host, args)?;
    let extra = if args.len() > 1 {
        args[1..].to_vec()
    } else {
        Vec::new()
    };
    let guards = pin_callback(host, cb, &extra);
    let id = QUEUES.with(|q| {
        let mut q = q.borrow_mut();
        let id = q.next_id;
        q.next_id += 1;
        q.immediates.push(PendingTimer {
            id,
            callback: cb,
            args: extra,
            guards,
        });
        id
    });
    Ok(Value::from_f64(id as f64))
}

fn js_clear_immediate(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let id = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))? as u64;
    QUEUES.with(|q| q.borrow_mut().cancelled_immediates.push(id));
    Ok(Value::UNDEFINED)
}
