//Se quiser comparar console.log linha a linha vs. acumular antes de imprimir:
let max: number = 100000;
let start = Date.now();
let buffer: string = "";

for (let i = 0; i < max; i++) {
  buffer += `rodou ${i + 1} vez...\n`;
}

console.log(buffer.length);
const end = Date.now();

console.log(`Tempo de execução: ${end - start} ms`);