//Ordenação: Array.prototype.sort com comparador numérico.
let max: number = 100000;
let rodadas: number = 20;
let start = Date.now();
let checksum: number = 0;

for (let r = 0; r < rodadas; r++) {
  const arr: number[] = [];
  for (let i = 0; i < max; i++) {
    arr.push((i * 37) % max);
  }
  arr.sort((a, b) => a - b);
  checksum += arr[Math.floor(max / 2)];
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);