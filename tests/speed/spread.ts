//Spread: cópia de objetos, espalhamento de arrays e desestruturação.
let max: number = 1500000;
let start = Date.now();
let checksum: number = 0;

const base = { a: 1, b: 2, c: 3 };
const extras = [9, 8, 7];

for (let i = 0; i < max; i++) {
  const copia = { ...base, id: i };
  const nums = [...extras, copia.id];
  const [primeiro, ...resto] = nums;
  const { a, b, ...restante } = copia;
  checksum += a + b + primeiro + resto.length + restante.c + copia.id;
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);