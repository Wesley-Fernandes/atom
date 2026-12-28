function f(x) { var x = 5; return x; }
function g(x) { for (var i=0;i<1;i++) { var x = 7; } return x; }
function h(x) { if (true) { var x = 9; } return x; }
function j(x) { for (var k in {a:1}) { var x = 11; } return x; }
console.log("f", f(1), "g", g(2), "h", h(3), "j", j(4));
