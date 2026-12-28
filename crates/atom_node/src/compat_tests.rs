//! Regressões de compatibilidade exercitadas por Express 4 e Koa 2.

use atom_runtime::AtomRuntime;
use atom_vm::VmContext;

use crate::install_node_compat;

#[test]
fn object_prototype_annexb_accessors_and_descriptors() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const assert = require("node:assert");
        const proto = {};
        const getter = function () { return this._value; };
        const setter = function (value) { this._value = value; };
        proto.__defineGetter__("value", getter);
        proto.__defineSetter__("value", setter);

        const descriptor = Object.getOwnPropertyDescriptor(proto, "value");
        assert.strictEqual(descriptor.get, getter);
        assert.strictEqual(descriptor.set, setter);
        assert.strictEqual(descriptor.enumerable, true);
        assert.strictEqual(descriptor.configurable, true);
        assert.strictEqual(proto.__lookupGetter__("value"), getter);
        assert.strictEqual(proto.__lookupSetter__("value"), setter);

        const child = Object.create(proto);
        child.value = 42;
        assert.strictEqual(child.value, 42);
        assert.strictEqual(child.__lookupGetter__("value"), getter);
        assert.strictEqual(child.__lookupSetter__("value"), setter);
        assert.strictEqual(({}).__lookupGetter__("missing"), undefined);
        assert.strictEqual(({}).__lookupSetter__("missing"), undefined);
        const data = { value: 1 };
        assert.strictEqual(data.__lookupGetter__("value"), undefined);
        assert.strictEqual(data.__lookupSetter__("value"), undefined);

        let getterError = null;
        try { ({}).__defineGetter__("x", 1); } catch (error) { getterError = error; }
        assert.ok(getterError instanceof TypeError);
        assert.ok(getterError.message.includes("Getter must be a function"));

        let setterError = null;
        try { ({}).__defineSetter__("x", 1); } catch (error) { setterError = error; }
        assert.ok(setterError instanceof TypeError);
        assert.ok(setterError.message.includes("Setter must be a function"));

        let nullError = null;
        try { Object.prototype.__defineGetter__.call(null, "x", getter); } catch (error) { nullError = error; }
        assert.ok(nullError instanceof TypeError);
        globalThis.__annexbAccessors = true;
        "#,
    )
    .unwrap();
    assert_eq!(
        ctx.get_global("__annexbAccessors").unwrap().as_bool(),
        Some(true)
    );
}

#[test]
fn net_server_listen_notifies_asynchronously_with_server_this() {
    let mut runtime = AtomRuntime::new(None).unwrap();
    install_node_compat(&mut runtime.ctx).unwrap();
    runtime
        .eval_code(
            r#"
            const assert = require("node:assert");
            const net = require("node:net");
            const events = [];
            const server = net.createServer();
            server.on("listening", function () {
                events.push(this === server ? "event:server" : "event:wrong");
            });
            const returned = server.listen(0, "127.0.0.1", function () {
                events.push(this === server ? "callback:server" : "callback:wrong");
                server.close();
            });
            assert.strictEqual(returned, server);
            events.push("sync");
            globalThis.__listenEvents = events;
            "#,
            false,
        )
        .unwrap();
    let events = runtime.ctx.get_global("__listenEvents").unwrap();
    assert_eq!(
        runtime.ctx.format_value(events).unwrap(),
        "sync,event:server,callback:server"
    );
}

#[test]
fn buffer_exposes_alloc_unsafe_slow() {
    let mut ctx = VmContext::new().unwrap();
    install_node_compat(&mut ctx).unwrap();
    ctx.eval_script(
        r#"
        const assert = require("node:assert");
        assert.strictEqual(typeof Buffer.allocUnsafeSlow, "function");
        const buffer = Buffer.allocUnsafeSlow(4);
        assert.strictEqual(Buffer.isBuffer(buffer), true);
        assert.strictEqual(buffer.length, 4);
        assert.strictEqual(buffer[0], 0);
        globalThis.__bufferAllocUnsafeSlow = true;
        "#,
    )
    .unwrap();
    assert_eq!(
        ctx.get_global("__bufferAllocUnsafeSlow").unwrap().as_bool(),
        Some(true)
    );
}
