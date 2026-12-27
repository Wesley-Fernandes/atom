//TypedArray: escrita e soma de inteiros de 32 bits sem sinal.
let max: number = 10000000;
let start = Date.now();

const arr = new Uint32Array(max);
for (let i = 0; i < max; i++) {
  arr[i] = (i * 3) >>> 0;
}

let soma: number = 0;
for (let i = 0; i < max; i++) {
  soma += arr[i];
}

const end = Date.now();

console.log(`Soma: ${soma}`);
console.log(`Tempo de execução: ${end - start} ms`);