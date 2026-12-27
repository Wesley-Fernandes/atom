//Promises: encadeamento serial de Promise.resolve com await.
let max: number = 200000;
let start = Date.now();
let acc: number = 0;

async function main(): Promise<void> {
  for (let i = 0; i < max; i++) {
    acc = await Promise.resolve(acc + 1);
  }
  const end = Date.now();

  console.log(`Resultado: ${acc}`);
  console.log(`Tempo de execução: ${end - start} ms`);
}

main();