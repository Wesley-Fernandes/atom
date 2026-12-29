// Named-property read/write hot loop for inline-cache measurements.
const iterations = 1_000_000;
const object = { value: 0 };
let checksum = 0;
const start = Date.now();

for (let i = 0; i < iterations; i++) {
  object.value = i;
  checksum += object.value;
}

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${Date.now() - start} ms`);
