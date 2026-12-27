//JSON: serialização e desserialização repetida de objetos aninhados.
let max: number = 20000;
let start = Date.now();
let checksum: number = 0;

const objeto = {
  id: 1,
  nome: "atom",
  tags: ["a", "b", "c"],
  ativo: true,
  dados: { x: 1.5, y: 2.5 },
};

for (let i = 0; i < max; i++) {
  const texto = JSON.stringify(objeto);
  const deVolta = JSON.parse(texto);
  checksum += deVolta.dados.x * 100;
}

const end = Date.now();

console.log(`Checksum: ${checksum}`);
console.log(`Tempo de execução: ${end - start} ms`);