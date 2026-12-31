# ATOM v2: plano de execução detalhado

**Meta:** interpretador novo e JIT otimizador próprios, sem V8 nem outro motor, mirando o nível do Node. A meta não é garantida: cada fase precisa provar o ganho com medição.

Medições e contexto: `ATOM_diagnostico_desempenho.md`. Caminhos abaixo são relativos à pasta `crates/`.

## Regras para a IA (ler antes de cada tarefa)

### Git
1. Rodar `git fetch`. Se a branch `v2` existir (local ou remota), entrar nela. Senão, `git switch -c v2` e `git push -u origin v2`.
2. Trabalhar e commitar somente na `v2`. Nunca usar `push --force`.
3. Uma tarefa por vez, na ordem do plano.
4. Ao terminar: testar, marcar `- [x]` neste arquivo, fazer um commit com o código e a marcação juntos e rodar `git push`.
5. Mensagem: `v2(T0.1): descrição curta`. Adicionar só os arquivos da tarefa.
6. Teste falhou: não marcar nem commitar. Push falhou: parar e avisar.

### Testes
1. Evitar ao máximo rodar tudo. Preferir: `cargo test -p <crate> <nome_do_teste>`.
2. Mudança de comportamento ganha teste unitário. Em correção de bug, o teste falha antes e passa depois.
3. Sem possibilidade de teste unitário: menor teste de integração possível, explicado no commit.
4. Crate inteiro só quando a mudança afetar vários módulos.
5. `cargo test --workspace` e benchmarks só nas tarefas de fechamento de fase.
6. Nunca apagar, ignorar ou afrouxar um teste para ele passar.

### Conduta
- Ler o código atual antes de mudar. Este plano pode estar desatualizado.
- Os itens "Como" são a direção sugerida. Se o código mostrar caminho melhor, explicar antes de mudar.
- Tarefa grande demais: dividir em subtarefas com checkbox antes de começar.
- Otimização precisa mudar o código executado ou o tempo medido. Contador não conta.
- `unsafe` só nos crates que já permitem (`atom_gc`, `atom_objects`, `atom_jit`, `atom_napi`), sempre com `// SAFETY:`.

## Termos usados
- **Shape:** descrição de quais propriedades um objeto tem e em que posição.
- **Inline cache (IC):** cada ponto do código lembra a última shape vista e a posição, para não procurar de novo.
- **Feedback:** registro dos tipos vistos em cada operação.
- **Guard:** checagem no código nativo de que a suposição de tipo ainda vale.
- **Deopt:** quando o guard falha, voltar do código nativo para o interpretador sem perder estado.
- **OSR:** trocar para código nativo no meio de um laço.
- **Stack map:** tabela que diz ao GC onde há referências nos frames.
- **Nursery:** área onde nascem objetos novos, coletada com frequência.
- **SSA/IR:** forma intermediária do código, usada para otimizar.

---

## Fase 0: preparação

- [x] **T0.1: branch `v2`**
  - Fazer: criar ou entrar na `v2` e adicionar este plano e o diagnóstico ao repositório.
  - Pronto quando: `git branch -vv` mostra a `v2` rastreando `origin/v2`.
  - Teste: nenhum.

- [x] **T0.2: microbenchmarks**
  - Fazer: criar `bench/micro.js` que imprime ns por operação para: laço vazio, chamada, método, closure, objeto literal, `new`, propriedade própria e herdada, global, `Math.floor`, concatenação, `toLowerCase`, `Buffer.from`.
  - Como: cada caso dentro de função, com aquecimento, e o mesmo arquivo rodando em Node e ATOM.
  - Pronto quando: os dois motores imprimem a mesma lista.
  - Teste: executar o arquivo nos dois.

- [x] **T0.3: benchmarks de servidor**
  - Fazer: `bench/tcp.js`, `bench/http.js`, `bench/express.js` e `bench/load.js`.
  - Como: o gerador mede req/s, p50, p95, p99 e respostas por conexão, com 1 e 10 conexões, e acusa resposta inválida.
  - Pronto quando: os três rodam nos dois motores sem erro.
  - Teste: uma execução curta de cada.

- [x] **T0.4: linha de base**
  - Fazer: salvar em `bench/baseline.md` os resultados de Node, ATOM e ATOM com `ATOM_NO_JIT=1`, com máquina, sistema e commit.
  - Como: sempre build `--release`, três execuções, usar a mediana.
  - Pronto quando: há números de todos os casos no Windows.
  - Teste: nenhum.

- [x] **T0.5: falhas existentes**
  - Fazer: rodar a suíte completa uma vez (exceção à regra de testes) e listar em `bench/falhas_conhecidas.md` o que já falha.
  - Pronto quando: a lista tem o nome de cada teste e o erro.

---

## Fase 1: correções da base atual

- [x] **T1.1: teste da recompilação**
  - Problema: o cache do JIT guarda uma assinatura de tipos por função e recompila quando ela muda.
  - Onde: `atom_interp/src/jit.rs` (`compiled_for`) e os testes do crate.
  - Fazer: teste que chama a mesma função 1.000 vezes alternando número e string no segundo argumento e conta `JitStats.compiled`.
  - Pronto quando: o teste falha no código atual. Guardar junto com a T1.3 no mesmo commit se a regra de não commitar teste falhando exigir.
  - Atenção: fora do Windows a compilação falha, então contar tentativas, não só sucessos.

- [x] **T1.2: uma só classificação de argumentos**
  - Problema: `direct_target_for` e `lookup_call` completam argumentos ausentes como `Int32`; `try_jit_top_frame` trata `undefined` como `Value`.
  - Fazer: uma função única que recebe o valor e devolve o tipo, usada nos três pontos. Ausente é `Value`.
  - Pronto quando: a mesma chamada gera a mesma assinatura pelos três caminhos.
  - Teste: unitário da função e de chamada com argumento faltando.

- [x] **T1.3: cache por assinatura**
  - Fazer: chave `(função, assinatura)` com limite pequeno (ex.: 2); passou do limite, compilar uma versão toda `Value` e ficar nela. Falha de compilação também fica em cache.
  - Pronto quando: o teste T1.1 mostra no máximo 3 compilações.
  - Teste: T1.1, mais um que confirma o resultado correto com os tipos alternados.

- [x] **T1.4: justiça entre conexões**
  - Problema: `_pump` lê o mesmo socket até `WouldBlock`; com 10 conexões algumas quase não são atendidas.
  - Onde: `atom_node/src/nd10_13_net_http.rs`.
  - Fazer: limitar leituras por socket em cada volta e recolocar o socket no fim da fila de prontos.
  - Atenção: o `mio` é edge-triggered. Sem recolocar na fila, o socket trava.
  - Pronto quando: no benchmark, as conexões recebem quantidades parecidas e o p99 cai.
  - Teste: integração com um socket que envia sem parar e outro que envia uma mensagem; o segundo precisa ser atendido.

- [x] **T1.5: erros só no caminho de erro**
  - Problema: `ok_or(RuntimeError::...)` cria o erro mesmo quando não há erro; o descarte apareceu com 16% no laço vazio.
  - Fazer: trocar por `ok_or_else` ou `let ... else` nos arquivos do caminho de execução (`interp.rs`, `vm_ops.rs`, `jit.rs`, `function.rs`).
  - Pronto quando: `drop_in_place<RuntimeError>` some do perfil do laço vazio.
  - Teste: testes já existentes de erros do interpretador, filtrados pelo nome.

- [x] **T1.6: índice em shapes grandes**
  - Problema: `ShapeTable::find` compara chave por chave.
  - Onde: `atom_objects/src/shape.rs`.
  - Fazer: acima de um número de chaves (medir; começar em 8), montar um mapa chave para posição sob demanda, sem copiar o mapa a cada transição.
  - Pronto quando: buscar a primeira e a última chave de um objeto com 500 custa parecido.
  - Teste: unitário de inserção, busca, remoção e ordem de enumeração.

- [x] **T1.7: cache de globais**
  - Problema: cada `Math` ou `Buffer` cria uma chave e percorre o objeto global duas vezes.
  - Onde: `resolve_name_from` e `get_property_value` em `atom_interp/src/vm_ops.rs`.
  - Fazer: guardar por instrução a posição encontrada e a versão do global; invalidar em criação, remoção, getter ou sombreamento.
  - Pronto quando: `Math.floor` fica perto do custo de um método comum.
  - Teste: reatribuir, apagar, redefinir com getter e criar `let` com o mesmo nome depois do cache aquecido.

- [x] **T1.8: verificar cache de nomes do JIT**
  - Suspeita (não testada): `host_resolve_name` em `atom_jit/src/lib.rs` grava o valor no cache, e uma reatribuição poderia não ser vista. O valor também pode não estar enraizado para o GC.
  - Fazer: primeiro escrever o teste (ler global em função quente, reatribuir, ler de novo). Só corrigir se falhar.
  - Pronto quando: o teste passa no Windows, com e sem `ATOM_GC_STRESS=1`.

- [x] **T1.9: fechamento da fase 1**
  - Fazer: suíte completa, benchmarks e tabela comparando com a T0.4.
  - Pronto quando: não há falha nova e o JIT não é mais lento que `ATOM_NO_JIT=1`.

---

## Fase 2: novo modelo de dados

O interpretador atual precisa continuar funcionando durante esta fase. Antes de qualquer GC que mova objetos (T2.10 em diante), desligar o JIT antigo, porque o código dele guarda referências que ficariam inválidas.

- [x] **T2.1: documento de projeto**
  - Fazer: `docs/v2/modelo.md` descrevendo como um valor é codificado, o cabeçalho e o layout de cada célula, como o GC acha referências e como migrar do `CellId`.
  - Pronto quando: você revisou e aprovou. Não seguir sem isso.

- [x] **T2.2: chaves internadas**
  - Fazer: cada nome de propriedade vira um `u32` único; shapes e ICs comparam inteiros. Manter a conversão para UTF-16 e suporte a símbolos.
  - Onde: `atom_objects` (`key.rs`, `interner.rs`, `shape.rs`).
  - Pronto quando: nenhuma busca quente aloca chave.
  - Teste: mesma string dá mesmo id; surrogates isolados; índices de array.

- [x] **T2.3: layout de objeto**
  - Fazer: cabeçalho, ponteiro da shape, alguns slots dentro do objeto e vetor externo para o excedente. Muitas remoções passam o objeto para modo dicionário.
  - Por quê: ler um campo vira uma comparação e uma leitura.
  - Pronto quando: a shape não cresce sem limite ao apagar e recriar propriedades.
  - Teste: inserir além dos slots internos, apagar, acessores, ordem das chaves.

- [x] **T2.4: acesso direto ao heap**
  - Fazer: substituir `Vec<Option<Cell>>` mais `match` no caminho quente por referência direta ou offset, atrás de uma API única.
  - Pronto quando: o tempo de ler propriedade cai no microbenchmark.
  - Teste: testes de `atom_gc` e de objetos.

- [x] **T2.5: tipo função**
  - Problema: função é um objeto comum com propriedades ocultas (`fun`, `env`, `home`, `this`), e cada acesso a uma delas aloca uma chave.
  - Onde: `atom_interp/src/function.rs` e `object.rs`.
  - Fazer: célula `Function` com campos diretos: código, ambiente, `this`, home e id nativo. Ela continua aceitando propriedades comuns.
  - Pronto quando: chamar uma função não faz busca de propriedade.
  - Teste: arrow, método com `super`, bound, construtor, nativa e propriedades adicionadas na função.

- [x] **T2.6: propriedades sob demanda**
  - Fazer: `name`, `length` e `prototype` só são criados quando lidos, listados ou alterados.
  - Pronto quando: criar closure fica várias vezes mais barato.
  - Teste: descritores, `Object.getOwnPropertyNames`, `delete` e reatribuição.

- [x] **T2.7: arrays densos**
  - Fazer: armazenamento separado para inteiros, doubles e valores genéricos; passa para esparso quando há buracos grandes.
  - Pronto quando: ler e escrever por índice não passa por chave de texto.
  - Teste: transições entre tipos, buracos, `length`, índice muito alto, getter no protótipo.

- [x] **T2.8: strings**
  - Fazer: representação de um byte para texto Latin-1 e ropes na concatenação, achatadas só quando lidas. Internar apenas nomes e literais, não todo resultado.
  - Por quê: hoje concatenar e converter Buffer em texto custa caro.
  - Pronto quando: montar uma resposta HTTP por concatenação deixa de ser quadrático.
  - Teste: indexação, comparação, hash, surrogates e rope profunda sem estouro de pilha.

- [x] **T2.9: memória de Buffer**
  - Problema: `slice` e `subarray` de Buffer hoje copiam os bytes (`native_buffer.rs`). No Node eles compartilham a memória, então também é diferença de comportamento.
  - Fazer: um bloco de bytes com referência, deslocamento e tamanho, usado por ArrayBuffer, TypedArray e Buffer.
  - Pronto quando: alterar um slice altera o original e criar slice não copia.
  - Teste: compartilhamento, limites negativos e `buf.buffer`.

- [ ] **T2.10: raízes precisas**
  - Fazer: todo lugar em Rust que segura referência durante uma alocação usa um handle que o GC consegue atualizar.
  - Onde: `atom_gc/src/roots.rs` e quem usa `Value` solto, inclusive builtins e N-API.
  - Pronto quando: um modo de teste que move tudo a cada alocação passa.
  - Atenção: é a tarefa mais delicada. Dividir por crate.
  - [x] **T2.10a: realocação em `atom_gc`**
    - Fazer: mapa de realocação, `CellData::update_refs`, reescrita das raízes e modo `ATOM_GC_MOVE=1` que move todas as células vivas a cada alocação.
    - Teste: handles, `RootArray`, `SlotArray`, `RootGuard` e referências de payload sobrevivem à realocação.
  - [ ] **T2.10b: referências em `atom_objects`**
    - Fazer: `update_refs` para objetos, arrays, funções, ropes, símbolos e payloads de builtin.
  - [ ] **T2.10c: interpretador e bibliotecas**
    - Fazer: estado persistente do runtime e `Value` temporários em handles; JIT antigo desligado no modo móvel; `atom_builtins`.
  - [ ] **T2.10d: camadas Node e N-API**
    - Fazer: `atom_node` e `atom_napi`; suíte focada passa com `ATOM_GC_MOVE=1`.

- [ ] **T2.11: barreira de escrita**
  - Fazer: toda escrita de referência passa por um único caminho que registra referências de objeto antigo para novo.
  - Pronto quando: um verificador em modo de depuração não encontra referência sem registro.
  - Teste: propriedade, elemento de array, ambiente, Map/Set e campo de função.

- [ ] **T2.12: nursery**
  - Fazer: alocar avançando um ponteiro em uma área fixa; cheia, dispara coleta menor.
  - Pronto quando: o microbenchmark de objeto literal cai.
  - Teste: objeto maior que o espaço livre e limite de memória.

- [ ] **T2.13: coleta geracional**
  - Fazer: copiar sobreviventes, promover os antigos e manter coleta completa para a geração antiga, incluindo WeakMap, WeakRef e finalização.
  - Nota: `collect_minor` existe hoje mas não é chamado. Revisar antes de reaproveitar.
  - Teste: promoção, ciclos, referências fracas e `ATOM_GC_STRESS=1`.

- [ ] **T2.14: fechamento da fase 2**
  - Fazer: suíte completa, GC em stress e benchmarks.

---

## Fase 3: novo interpretador

- [ ] **T3.1: documento de projeto**
  - Fazer: `docs/v2/interpretador.md` com o conjunto de instruções, o layout do frame, a convenção de chamada, exceções e feedback. O mesmo frame será usado pelos JITs.
  - Pronto quando: você aprovou.

- [ ] **T3.2: flag de alternância**
  - Fazer: `ATOM_INTERP=v2` escolhe o novo; o atual segue padrão até a T3.17.
  - Teste: um script simples nos dois.

- [ ] **T3.3: pré-decodificação**
  - Problema: o bytecode é decodificado a cada execução (14% no laço vazio).
  - Fazer: converter uma vez para um vetor de instruções com operandos prontos, mantendo o mapa para número de linha.
  - Teste: ida e volta das instruções, saltos e linha de erro.

- [ ] **T3.4: pilha única**
  - Fazer: pilha contígua de slots; cada frame tem cabeçalho fixo, argumentos e registradores. O GC varre a pilha direto.
  - Pronto quando: entrar em uma função não aloca nem registra raízes.
  - Teste: recursão funda gera `RangeError`, sem derrubar o processo.

- [ ] **T3.5: laço de despacho**
  - Fazer: manter `pc`, base do frame e constantes em variáveis locais, salvando só ao sair do laço.
  - Teste: erro no meio do laço aponta a instrução certa.

- [ ] **T3.6: instruções básicas**
  - Fazer: cargas, gravações, aritmética, comparações, lógica e saltos, com caminho rápido para inteiro e double.
  - Teste: overflow de int32, `-0`, `NaN`, BigInt e coerções.

- [ ] **T3.7: escopos no compilador**
  - Fazer: o compilador decide: local em registrador, capturada em (nível, índice), global em célula. `eval` e `with` usam caminho lento.
  - Onde: `atom_compiler/src/scope_info.rs`.
  - Pronto quando: não há busca por nome em código comum.
  - Teste: TDZ, sombreamento, closure em laço com `let` e `eval`.

- [ ] **T3.8: chamadas sem alocação**
  - Fazer: argumentos já posicionados pelo chamador; o ambiente só é criado se houver variável capturada.
  - Pronto quando: chamada abaixo de 100 ns na máquina de referência (meta).
  - Teste: argumentos a menos e a mais, rest, spread.

- [ ] **T3.9: recursos de função**
  - Fazer: closures, `this` (estrito e não estrito), `arguments`, `new`, classes, `super` e campos.
  - Teste: um unitário por recurso.

- [ ] **T3.10: IC de propriedades**
  - Fazer: monomórfico, polimórfico (até 4) e megamórfico, para leitura e escrita, próprias e herdadas, incluindo getter e setter.
  - Teste: mudar a shape, mudar o protótipo e adicionar propriedade que sombreia.

- [ ] **T3.11: IC de chamadas e invalidação**
  - Fazer: lembrar a função chamada em cada ponto; marcar protótipos para invalidar os ICs dependentes quando mudarem.
  - Teste: substituir método no protótipo depois de aquecido e `Object.setPrototypeOf`.

- [ ] **T3.12: exceções**
  - Fazer: tabela de intervalos por função; `try` sem custo quando nada é lançado.
  - Teste: `finally` com `return`, `break`, `continue` e exceção atravessando código nativo.

- [ ] **T3.13: generators, async e módulos**
  - Fazer: salvar e restaurar o frame na suspensão; `await` e módulos com a mesma ordem de microtasks do Node.
  - Teste: ordem de execução comparada com o Node.

- [ ] **T3.14: vetor de feedback**
  - Fazer: por função, registrar tipos de operandos, shapes e alvos de chamada.
  - Pronto quando: um comando de diagnóstico mostra o feedback.
  - Teste: estados mono, poli e megamórfico.

- [ ] **T3.15: quickening**
  - Fazer: reescrever instruções para versões especializadas (ex.: `AddInt`) com volta à genérica quando o tipo mudar, sem alternar indefinidamente.
  - Teste: troca de tipo depois de especializar.

- [ ] **T3.16: fechamento da fase 3**
  - Fazer: suíte completa, Test262 (se a pasta `tests/test262` estiver disponível) e benchmarks nos dois interpretadores.
  - Pronto quando: o novo não falha em nada que o atual passa e é mais rápido.

- [ ] **T3.17: trocar o padrão**
  - Fazer: tornar o novo padrão e apagar o antigo e o JIT que dependia dele, depois da sua aprovação. O `ATOM_NO_JIT` continua existindo.

---

## Fase 4: JIT baseline
Compila rápido e não aposta em tipos. Aproveitar do atual: memória W^X, emissor x64, liveness, stack maps, OSR e testes.

- [ ] **T4.1: documento e backend**
  - Fazer: comparar Cranelift (hoje não usado, apesar do README) com o emissor próprio: tempo de compilação, plataformas, stack maps e deopt.
  - Pronto quando: você escolheu.

- [ ] **T4.2: memória executável em Linux e macOS**
  - Onde: `atom_jit/src/wx_memory.rs`.
  - Fazer: `mmap` e `mprotect`, mantendo W^X e a limpeza de cache de instruções onde for necessária.
  - Teste: compilar e executar uma função mínima em cada sistema.

- [ ] **T4.3: convenção System V**
  - Fazer: abstrair registradores, pilha e unwind para Win64 e System V.
  - Teste: chamadas entre Rust e código gerado nas duas.

- [ ] **T4.4: compilar só o que é quente**
  - Fazer: contador de chamadas e de voltas de laço, com limiares ajustáveis.
  - Teste: função chamada uma vez não compila.

- [ ] **T4.5: cobrir as instruções**
  - Fazer: tradução de cada instrução, usando o mesmo frame do interpretador. Nunca recompilar por mudança de tipo. Entregar em grupos (dividir em subtarefas).
  - Teste: um caso por instrução, comparando com o interpretador.

- [ ] **T4.6: ICs no código nativo**
  - Fazer: o código nativo lê o mesmo IC do interpretador e só chama Rust quando erra.
  - Teste: acerto, erro e invalidação.

- [ ] **T4.7: chamadas**
  - Fazer: JIT para JIT direto, JIT para interpretador e nativo, sem passar por host genérico.
  - Teste: recursão mútua entre compilada e não compilada.

- [ ] **T4.8: GC e frames nativos**
  - Fazer: stack map em todo ponto que pode alocar; referências embutidas no código registradas e atualizadas pelo GC.
  - Teste: GC em stress com objetos movendo durante código nativo.

- [ ] **T4.9: exceções em código nativo**
  - Fazer: achar o handler e sair dos frames nativos corretamente.
  - Teste: lançar e capturar entre frames dos dois tipos.

- [ ] **T4.10: OSR**
  - Fazer: entrar no código nativo no cabeçalho de laço quente.
  - Teste: laço único longo com variáveis vivas.

- [ ] **T4.11: comparação com e sem JIT**
  - Fazer: rodar os mesmos scripts nos dois modos e comparar saída e erros.
  - Pronto quando: o conjunto passa nos dois.

- [ ] **T4.12: fechamento da fase 4**
  - Fazer: suíte completa e benchmarks.

---

## Fase 5: JIT otimizador
Usa o feedback para apostar em tipos e volta ao interpretador quando erra. Um erro aqui pode dar resultado errado sem aviso.

- [ ] **T5.1: projeto da IR**
  - Fazer: documento com tipos de nós, efeitos, controle de fluxo e onde ficam os pontos de deopt.
  - Pronto quando: você aprovou.

- [ ] **T5.2: construir a IR**
  - Fazer: transformar bytecode mais feedback em SSA.
  - Teste: comparar o texto da IR de funções pequenas com o esperado.

- [ ] **T5.3: verificador**
  - Fazer: checar definições, tipos e controle depois de cada passe, em builds de depuração.
  - Teste: IRs quebradas de propósito são rejeitadas.

- [ ] **T5.4: código sem otimizar**
  - Fazer: gerar código nativo da IR e validar contra o baseline antes de qualquer passe.
  - Teste: comparação de resultados.

- [ ] **T5.5: deopt**
  - Fazer: em cada guard, saber onde está cada valor e reconstruir o frame, inclusive de funções embutidas.
  - Teste: forçar deopt em todos os guards, um por vez, sem repetir efeitos já feitos.

- [ ] **T5.6: especialização**
  - Fazer: trocar operações genéricas por versões de tipo e shape protegidas por guard.
  - Teste: tipo inesperado, overflow e shape alterada.

- [ ] **T5.7: sem boxing**
  - Fazer: manter inteiros e doubles em registradores, convertendo só quando o valor sai.
  - Teste: `-0`, `NaN`, limites de int32 e deopt com valor cru.

- [ ] **T5.8: inlining**
  - Fazer: copiar o corpo de funções pequenas e quentes para o chamador, com limite de tamanho e profundidade.
  - Teste: stack trace correta, exceção e redefinição da função.

- [ ] **T5.9: redundâncias**
  - Fazer: remover guards e cálculos repetidos, respeitando efeitos colaterais.
  - Teste: chamada no meio que muda a shape não pode eliminar o segundo guard.

- [ ] **T5.10: fora do laço**
  - Fazer: mover o que não muda para antes do laço.
  - Teste: laço com zero voltas e efeito que invalida o valor.

- [ ] **T5.11: checagem de limites**
  - Fazer: remover quando o índice for comprovadamente válido.
  - Teste: array que encolhe dentro do laço.

- [ ] **T5.12: análise de escape**
  - Fazer: objeto que não sai da função vira variáveis; deopt recria o objeto.
  - Nota: a passagem atual só conta alocações. Escrever de novo.
  - Teste: objeto que escapa por um caminho raro.

- [ ] **T5.13: registradores**
  - Só se o backend for próprio: alocação por varredura linear, com spill.
  - Teste: muitas variáveis vivas ao mesmo tempo.

- [ ] **T5.14: limite de deopts**
  - Fazer: depois de várias falhas, descartar o código e recompilar menos especializado ou ficar no baseline.
  - Teste: tipos alternando não geram ciclo de compilação.

- [ ] **T5.15: fuzzing comparativo**
  - Fazer: gerar programas e comparar interpretador, baseline e otimizador.
  - Pronto quando: cada divergência virou um teste unitário.

- [ ] **T5.16: fechamento da fase 5**
  - Fazer: suíte completa, Test262 e benchmarks.

---

## Fase 6: camada Node
Pode ser adiantada depois da fase 3, se o foco for HTTP.

- [ ] **T6.1: resultado do parser HTTP**
  - Hoje: o parser já é Rust (`__atom_http_try_parse_buf`), mas monta o objeto propriedade por propriedade.
  - Fazer: criar o objeto com shape pronta e reaproveitar as strings de métodos e headers comuns.
  - Teste: headers repetidos, requisição parcial, pipelining e proteção contra smuggling.

- [ ] **T6.2: resposta HTTP nativa**
  - Hoje: `ServerResponse.end` monta o texto em JavaScript, header por header.
  - Fazer: passar status, headers e corpo para Rust, que escreve os bytes em um buffer reutilizado.
  - Teste: comparar byte a byte com o esperado, incluindo UTF-8, corpo binário e headers repetidos.
  - Atenção: hoje corpo binário passa por `toString("utf8")`, o que o corrompe. Cobrir com teste.

- [ ] **T6.3: operações de Buffer**
  - Hoje: `from`, `concat`, `slice` e `toString` **já são nativos** (`nd04_buffer_streams.rs` e `native_buffer.rs`). O custo está no invólucro em JavaScript, nas cópias intermediárias e na criação da string.
  - `from`: chamar direto o nativo, sem a cadeia de `instanceof` em JS; texto UTF-8 copiado uma única vez.
  - `concat`: somar os tamanhos e copiar uma vez para o destino, sem um vetor temporário por pedaço.
  - `slice`: usar a memória compartilhada da T2.9.
  - `toString`: converter direto da memória do Buffer para a string, sem vetor intermediário e sem internar.
  - Pronto quando: `Buffer.from` de texto curto fica perto do tempo do Node (hoje 12.000 ns contra 1.000).
  - Teste: cada encoding (utf8, hex, base64, latin1), bytes inválidos, vazio e limites.

- [ ] **T6.4: EventEmitter**
  - Hoje: em JavaScript; `emit` copia a lista de listeners a cada evento.
  - Fazer: guardar um único listener direto, sem array, e copiar a lista só quando houver mais de um. Manter em JS se o motor novo já resolver.
  - Teste: remover durante o `emit`, `once`, ordem, evento `error` sem listener.

- [ ] **T6.5: event loop**
  - Hoje: o loop chama uma função JavaScript de poll, que pergunta ao Rust o que está pronto.
  - Fazer: o Rust faz o poll e chama JavaScript só quando há evento; sem espera ocupada quando ocioso.
  - Atenção: manter a ordem de fases e microtasks do Node.
  - Teste: ordem entre timers, `setImmediate`, `nextTick` e promises; uso de CPU parado.

- [ ] **T6.6: fechamento**
  - Fazer: suíte completa e comparação final com o Node no Windows e no Linux, com o mesmo script da T0.4.