//Classes: instanciação, propriedades e chamadas de método.
class Ponto {
  x: number;
  y: number;

  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }

  soma(): number {
    return this.x + this.y;
  }
}

let max: number = 2000000;
let start = Date.now();
let acc: number = 0;

for (let i = 0; i < max; i++) {
  const p = new Ponto(i, i + 1);
  acc += p.soma();
}

const end = Date.now();

console.log(`Resultado: ${acc}`);
console.log(`Tempo de execução: ${end - start} ms`);