function f(module, exports) {
    var module = { x: 1 };
    console.log("module", module, "exports===module", exports === module);
}
const m = { e: 1 };
f(m, m);

const test = require("./_probe-dir2");
console.log("dir2 keys", Object.keys(test), test);
