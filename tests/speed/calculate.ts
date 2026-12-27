//Isola o laço e a matemática sem o custo do terminal.
let max: number = 10000000;
let start = Date.now();
let acc: number = 0;

for (let i = 0; i < max; i++) {
  acc += (i * 3) % 7;
}

const end = Date.now();

console.log(`Resultado: ${acc}`);
console.log(`Tempo de execução: ${end - start} ms`);