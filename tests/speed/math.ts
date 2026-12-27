//Math: funções trigonométricas, raiz e potência em ponto flutuante.
let max: number = 500000;
let start = Date.now();
let acc: number = 0;

for (let i = 1; i <= max; i++) {
  acc += Math.sqrt(i) + Math.sin(i) + Math.pow(i % 10, 2) + Math.abs(i - 1000);
}

const end = Date.now();

console.log(`Resultado: ${acc}`);
console.log(`Tempo de execução: ${end - start} ms`);