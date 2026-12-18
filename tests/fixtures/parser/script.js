// Script válido para o teste de fumaça do parser (FE-01).
function soma(a, b = 1) {
  return a + b;
}

const valores = [1, 2, 3].map((n) => soma(n));
let total = 0;
for (const valor of valores) {
  total += valor;
}
total;
