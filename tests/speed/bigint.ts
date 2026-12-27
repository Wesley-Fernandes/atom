//BigInt: aritmética de inteiros arbitrários além de 2^53.
let max: number = 500000;
let start = Date.now();
let acc: bigint = 0n;

for (let i = 1; i <= max; i++) {
  acc += BigInt(i);
}

const end = Date.now();

console.log(`Resultado: ${acc.toString()}`);
console.log(`Tempo de execução: ${end - start} ms`);