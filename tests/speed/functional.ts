//Funcional: filter, map e reduce sobre arrays.
let max: number = 500000;
let rodadas: number = 6;
let start = Date.now();
let checksum: number = 0;

const lista: number[] = [];
for (let i = 0; i < max; i++) {
  lista.push(i % 100);
}

for (let r = 0; r < rodadas; r++) {
  const pares = lista.filter(v => v % 2 === 0);
  const soma = pares.reduce((acc, v) => acc + v, 0);
  const mapeado = pares.map(v => v * 2);
  checksum += soma + mapeado[0];
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);