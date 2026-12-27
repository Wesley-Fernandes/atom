//Testa concatenação, interpolação e string interning sem jogar tudo no stdout.
let max: number = 300000;
let start = Date.now();
let resultado: number = 0;

const prefixo = "item";

for (let i = 0; i < max; i++) {
  const chave = `${prefixo}-${i % 1000}`;
  const texto = chave + ":" + String(i);
  resultado += texto.length + chave.length;
}

const end = Date.now();

console.log(`Resultado: ${resultado}`);
console.log(`Tempo de execução: ${end - start} ms`);
