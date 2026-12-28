const e = require("iconv-lite/encodings");
console.log("direct enc keys", Object.keys(e).slice(0, 10), Object.keys(e).length);
console.log("e.exports", typeof e.exports, e.exports && Object.keys(e.exports).slice(0,10));
console.log("hasOwn exports", Object.prototype.hasOwnProperty.call(e, "exports"), Object.prototype.hasOwnProperty.call(e, "utf8"));
const e2 = require("./_probe-dir");
console.log("dir keys", Object.keys(e2), e2.value);
