//Map/Set: inserção, lookup e iteração em tabelas hash.
let max: number = 2000000;
let start = Date.now();

const mapa = new Map<number, number>();
for (let i = 0; i < max; i++) {
  mapa.set(i % 100000, i);
}

let checksum: number = 0;
for (let i = 0; i < max; i++) {
  checksum += mapa.get(i % 100000) ?? 0;
}

const conjunto = new Set<number>();
for (let i = 0; i < max; i++) {
  conjunto.add(i % 1000);
}
for (const valor of conjunto) {
  checksum += valor;
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);