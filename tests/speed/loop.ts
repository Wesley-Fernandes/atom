let max:number = 100000;

let start = Date.now();

for (let i = 0; i<max; i++){

	console.log(`rodou ${i+1} vez...`);

}

const end = Date.now();


console.log("Circuito finaliados.")
console.log(`Tempo de execução: ${end - start} ms`)