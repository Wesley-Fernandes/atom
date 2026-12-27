//Generators: funções geradoras e iteração com for...of.
function* gerador(max: number) {
  for (let i = 0; i < max; i++) {
    yield i * i;
  }
}

let max: number = 2000000;
let start = Date.now();
let acc: number = 0;

for (const valor of gerador(max)) {
  acc += valor;
}

const end = Date.now();

console.log(`Resultado: ${acc}`);
console.log(`Tempo de execução: ${end - start} ms`);