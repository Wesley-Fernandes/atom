// Fixture de escopo (FE-02): TDZ de let/const/class, parâmetros e catch.
let antes = depois;
const depois = 1;
class Base extends Base {}
function simples(x) {
  return x;
}
function naoSimples(x = y, y = 1) {
  return x + y;
}
try {
  throw new Error("tdz");
} catch (erro) {
  erro;
}
try {
  throw {};
} catch ({ causa = motivo, motivo = "x" }) {
  causa;
}
