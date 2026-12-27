//RegExp: busca com captura de grupos sobre texto fixo.
let max: number = 200000;
let start = Date.now();
let checksum: number = 0;

const regex = /([a-z]+)-(\d+)/g;
const texto = "item-123 item-456 item-789 ";

for (let i = 0; i < max; i++) {
  regex.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = regex.exec(texto)) !== null) {
    checksum += Number(m[2] ?? 0);
  }
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);