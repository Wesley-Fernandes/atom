use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::time::Duration;

use atom_vm::{BuiltinHost, HostError, Value, VmContext};

use crate::AtomRuntime;
use crate::cache::BytecodeCache;
use crate::event_loop::{EventLoop, LoopPhase};
use crate::loader::{is_declaration_file, resolve_module_path};
use crate::timers::{install_timers, run_event_loop};
use crate::watch::{WatchState, hot_reload_module};

static IO_POLL_CALLS: AtomicUsize = AtomicUsize::new(0);
static IO_TIMER_BOUND_MS: AtomicI32 = AtomicI32::new(-1);

fn test_io_poll_timeout(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let call = IO_POLL_CALLS.fetch_add(1, Ordering::SeqCst);
    if call == 1 {
        IO_TIMER_BOUND_MS.store(
            args.first()
                .and_then(|value| value.as_int32())
                .unwrap_or(-1),
            Ordering::SeqCst,
        );
    }
    Ok(if call == 0 { Value::TRUE } else { Value::FALSE })
}

#[test]
fn rt02_event_loop_phases_and_threadpool() {
    let mut ctx = VmContext::new().unwrap();
    let mut ev = EventLoop::with_pool_size(2);

    ev.spawn_pool_task(
        || 21 * 2,
        |ctx, ans| {
            ctx.set_global("poolResult", atom_vm::Value::from_f64(f64::from(ans)))?;
            Ok(())
        },
    );
    ev.run(&mut ctx).unwrap();

    assert_eq!(
        ctx.get_global("poolResult").unwrap().as_f64().unwrap(),
        42.0
    );
    assert!(ev.phase_trace.contains(&LoopPhase::Timers));
    assert!(ev.phase_trace.contains(&LoopPhase::Poll));
    assert!(ev.phase_trace.contains(&LoopPhase::Check));
}

#[test]
fn io_poll_wait_is_bounded_by_next_timer() {
    IO_POLL_CALLS.store(0, Ordering::SeqCst);
    IO_TIMER_BOUND_MS.store(-1, Ordering::SeqCst);
    let mut ctx = VmContext::new().unwrap();
    ctx.register_global_fn("__test_io_poll", 0, test_io_poll_timeout)
        .unwrap();
    let mut event_loop = EventLoop::new();
    event_loop.set_io_poll(&mut ctx, "__test_io_poll").unwrap();
    let callback = ctx.eval_expression("() => {}").unwrap();
    let _callback_root = ctx.pin(callback);
    event_loop.schedule_timer(Duration::from_millis(40), None, callback, Vec::new());

    event_loop.run(&mut ctx).unwrap();

    assert!(IO_POLL_CALLS.load(Ordering::SeqCst) >= 2);
    let timeout = IO_TIMER_BOUND_MS.load(Ordering::SeqCst);
    assert!(
        (0..=40).contains(&timeout),
        "I/O poll timeout exceeded the next timer: {timeout}ms"
    );
}

#[test]
fn rt03_next_tick_microtasks_timers_immediate_order() {
    let mut rt = AtomRuntime::new(None).unwrap();
    rt.eval_code(
        "
        globalThis.order = [];
        setTimeout(() => order.push('timeout'), 0);
        setImmediate(() => order.push('immediate'));
        Promise.resolve().then(() => order.push('promise'));
        process.nextTick(() => order.push('nextTick'));
        order.push('sync');
        ",
        false,
    )
    .unwrap();

    let joined = rt
        .ctx
        .eval_expression("globalThis.order.join(',')")
        .unwrap();
    let s = rt.ctx.format_value(joined).unwrap();
    // sync -> nextTick -> promise -> timeout -> immediate
    assert_eq!(s, "sync,nextTick,promise,timeout,immediate");
}

#[test]
fn rt04_rt05_rt08_esm_cjs_and_extension_resolution() {
    let tmp = std::env::temp_dir().join("atom_rt_test_loader");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("sub")).unwrap();

    std::fs::write(tmp.join("helper.js"), "export const val = 10;").unwrap();
    std::fs::write(
        tmp.join("main.ts"),
        "import { val } from './helper';\nexport const total: number = val + 32;\nglobalThis.esmTotal = total;\n",
    )
    .unwrap();
    std::fs::write(
        tmp.join("cjs.cjs"),
        "module.exports = { file: __filename, dir: __dirname, num: 77 };",
    )
    .unwrap();
    std::fs::create_dir_all(tmp.join("node_modules/dual-entry")).unwrap();
    std::fs::write(
        tmp.join("node_modules/dual-entry/package.json"),
        r#"{"main":"index.cjs","module":"index.mjs"}"#,
    )
    .unwrap();
    std::fs::write(
        tmp.join("node_modules/dual-entry/index.cjs"),
        "module.exports = 'commonjs-entry';",
    )
    .unwrap();
    std::fs::write(
        tmp.join("node_modules/dual-entry/index.mjs"),
        "export default 'module-entry';",
    )
    .unwrap();
    std::fs::write(
        tmp.join("require-dual.cjs"),
        "module.exports = require('dual-entry');",
    )
    .unwrap();
    std::fs::write(
        tmp.join("sub/lazy.cjs"),
        "module.exports = function () { return require('./nested'); };",
    )
    .unwrap();
    std::fs::write(
        tmp.join("sub/nested.js"),
        "module.exports = 'lazy-relative';",
    )
    .unwrap();
    std::fs::write(
        tmp.join("require-lazy.cjs"),
        "module.exports = require('./sub/lazy.cjs')();",
    )
    .unwrap();
    std::fs::write(tmp.join("only.d.ts"), "export const nope: number;").unwrap();
    std::fs::write(tmp.join("sub/index.ts"), "export const ok = true;").unwrap();

    // RT-08: sem extensão e nunca .d.ts
    assert!(is_declaration_file(&tmp.join("only.d.ts")));
    assert!(resolve_module_path("./only", &tmp).is_err());
    let resolved_main = resolve_module_path("./main", &tmp).unwrap();
    assert!(resolved_main.ends_with("main.ts"));
    let resolved_sub = resolve_module_path("./sub", &tmp).unwrap();
    assert!(resolved_sub.ends_with("index.ts"));

    let mut rt = AtomRuntime::new(None).unwrap();
    rt.run_entry("./main", &tmp).unwrap();
    assert_eq!(
        rt.ctx.get_global("esmTotal").unwrap().as_f64().unwrap(),
        42.0
    );

    // RT-05: CJS com caminhos Windows
    let cjs_exports = rt
        .loader
        .load_file(&mut rt.ctx, &tmp.join("cjs.cjs"))
        .unwrap();
    let num = rt
        .ctx
        .host_mut()
        .get_property(cjs_exports, &atom_vm::PropertyKey::from_utf8("num"))
        .unwrap();
    assert_eq!(num.as_f64().unwrap(), 77.0);

    let cjs_entry = rt
        .loader
        .load_file(&mut rt.ctx, &tmp.join("require-dual.cjs"))
        .unwrap();
    assert_eq!(rt.ctx.format_value(cjs_entry).unwrap(), "commonjs-entry");
    let lazy_entry = rt
        .loader
        .load_file(&mut rt.ctx, &tmp.join("require-lazy.cjs"))
        .unwrap();
    assert_eq!(rt.ctx.format_value(lazy_entry).unwrap(), "lazy-relative");
    assert!(
        resolve_module_path("dual-entry", &tmp)
            .unwrap()
            .ends_with("index.mjs")
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn rt11_gc_reused_builtin_cell_does_not_redirect_array_properties() {
    let tmp = std::env::temp_dir().join("atom_rt_test_gc_builtin_reuse");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    std::fs::write(
        tmp.join("mime_score.js"),
        r#"
var FACET_SCORES = { 'prs.': 100, 'x-': 200, 'x.': 300, 'vnd.': 400, default: 900 };
var SOURCE_SCORES = { nginx: 10, apache: 20, iana: 40, default: 30 };
var TYPE_SCORES = { application: 1, font: 2, audio: 2, video: 3, default: 0 };
module.exports = function mimeScore(mimeType, source = 'default') {
  let stage = 'start';
  let parts;
  let type;
  let subtype;
  let facet;
  try {
    stage = 'split';
    parts = mimeType.split('/');
    stage = 'index';
    type = parts[0];
    subtype = parts[1];
    stage = 'replace';
    facet = subtype.replace(/(\.|x-).*/, '$1');
    stage = 'facet';
    const facetScore = FACET_SCORES[facet] || FACET_SCORES.default;
    stage = 'source';
    const sourceScore = SOURCE_SCORES[source] || SOURCE_SCORES.default;
    stage = 'type';
    const typeScore = TYPE_SCORES[type] || TYPE_SCORES.default;
    stage = 'length';
    const lengthScore = 1 - mimeType.length / 100;
    return facetScore + sourceScore + typeScore + lengthScore;
  } catch (e) {
    return 'THROW stage=' + stage + ' parts=' + parts.length +
      ' keys=' + Object.keys(parts).join(',') + ' err=' + (e && e.message);
  }
};
"#,
    )
    .unwrap();
    std::fs::write(
        tmp.join("main.js"),
        r#"
const mimeScore = require('./mime_score.js');
for (let i = 0; i < 12; i++) {
  const result = mimeScore('application/ssml+xml', 'iana');
  if (typeof result === 'string') {
    throw new Error(result);
  }
}
globalThis.gcReuseResult = 'ok';
"#,
    )
    .unwrap();

    let mut rt = AtomRuntime::new(None).unwrap();
    rt.run_entry("./main.js", &tmp).unwrap();
    let result = rt.ctx.get_global("gcReuseResult").unwrap();
    assert_eq!(rt.ctx.format_value(result).unwrap(), "ok");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn rt07_bytecode_cache_hit_and_invalidation() {
    let dir = std::env::temp_dir().join("atom_rt_test_cache");
    let _ = std::fs::remove_dir_all(&dir);
    let mut cache = BytecodeCache::new(Some(dir.clone()));

    cache.put("a.ts", "const x = 1;", b"BYTECODE_V1");
    assert_eq!(
        cache.get("a.ts", "const x = 1;").as_deref(),
        Some(b"BYTECODE_V1".as_slice())
    );
    // Alteração no fonte invalida o cache
    assert_eq!(cache.get("a.ts", "const x = 2;"), None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rt09_rt10_watch_and_hot_reload_preserves_state() {
    let tmp = std::env::temp_dir().join("atom_rt_test_watch");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let entry_js = tmp.join("index.js");
    std::fs::write(
        &entry_js,
        "globalThis.counter = (globalThis.counter || 0) + 1;",
    )
    .unwrap();

    let mut ctx = VmContext::new().unwrap();
    install_timers(&mut ctx).unwrap();
    let mut ev = EventLoop::new();
    let mut loader = crate::loader::ModuleLoader::new();

    loader.load_file(&mut ctx, &entry_js).unwrap();
    assert_eq!(ctx.get_global("counter").unwrap().as_f64().unwrap(), 1.0);

    // RT-10: hot reload preserva globalThis e não duplica timers antigos
    ev.schedule_timer(
        Duration::from_secs(60),
        None,
        atom_vm::Value::UNDEFINED,
        vec![],
    );
    hot_reload_module(&mut ctx, &mut loader, &mut ev, &entry_js).unwrap();
    assert_eq!(ctx.get_global("counter").unwrap().as_f64().unwrap(), 2.0);
    run_event_loop(&mut ev, &mut ctx).unwrap();

    // RT-09: criar index.ts ao lado de index.js dispara detecção de troca de entrada
    let mut ws = WatchState::new("index", vec![]);
    ws.track_files(&loader.loaded_files);
    assert!(!ws.poll_changes(&entry_js));
    std::fs::write(tmp.join("index.ts"), "globalThis.counter = 99;").unwrap();
    assert!(ws.poll_changes(&entry_js));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn rel03_devtools_inspector_breakpoint_on_ts() {
    let mut dbg = crate::inspector::InspectorSession::new();
    let en = dbg.handle_cdp_message(1, "Debugger.enable", "", 0);
    assert!(en.contains("atom-1"));
    let bp = dbg.handle_cdp_message(2, "Debugger.setBreakpointByUrl", "app.ts", 12);
    assert!(bp.contains("bp-1"));
    assert!(dbg.should_pause("app.ts", 12));
    assert!(dbg.paused);
    let _ = dbg.handle_cdp_message(3, "Debugger.resume", "", 0);
    assert!(!dbg.paused);
}
