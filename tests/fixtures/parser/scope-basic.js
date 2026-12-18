// Fixture de escopo (FE-02): locais, capturadas, blocos, classes e catch.
function externo(a, { b } = {}, ...resto) {
  const local = a + b;
  var hoisted = 0;
  let mutavel = 1;
  {
    let bloco = local;
    mutavel += bloco;
  }
  class Caixa {
    static valor = local;
    static {
      local;
    }
    metodo() {
      return local + mutavel;
    }
  }
  hoisted = mutavel;
  const seta = () => local + hoisted + resto.length;
  try {
    throw local;
  } catch ({ message = mutavel }) {
    console.log(message);
  }
  return seta;
}
externo(1);
