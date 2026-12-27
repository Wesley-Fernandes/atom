//Mede pressão no heap, criação de objetos curtos e garbage collector.
let max: number = 500000;
let start = Date.now();
let checksum: number = 0;

for (let i = 0; i < max; i++) {
  const ponto = { x: i, y: i * 2, tag: i % 10 };
  checksum += ponto.x + ponto.y - ponto.tag;
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);