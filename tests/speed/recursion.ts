//Mede profundidade de pilha, frames e chamadas de função.

function fib(n: number): number {
  if (n <= 1) return n;
  return fib(n - 1) + fib(n - 2);
}

let start = Date.now();
let resultado: number = fib(35);
const end = Date.now();

console.log(`Fib(35): ${resultado}`);
console.log(`Tempo de execução: ${end - start} ms`);