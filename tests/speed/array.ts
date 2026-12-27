//Avalia acesso indexado, push e leitura sequencial.
let max: number = 1000000;
let start = Date.now();
let lista: any = [];

for (let i = 0; i < max; i++) {
  lista.push(i);
}

let soma: number = 0;
for (let i = 0; i < lista.length; i++) {
    soma += lista[i];
}

const end = Date.now();

console.log(`Soma: ${soma}`);
console.log(`Tempo de execução: ${end - start} ms`);