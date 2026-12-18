// Runner de um teste do test262 sobre o Node.js (engine de validação do harness).
// Recebe o caminho de um job JSON e imprime uma linha T262_RESULT:<json>.
// Uso: node --experimental-vm-modules --expose-gc --no-warnings node_runner.mjs job.json

import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { pathToFileURL } from 'node:url';

const job = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const result = { status: 'pass', phase: '', name: '', message: '' };

function errorName(error) {
  if (error && typeof error === 'object' && 'name' in error) {
    return String(error.name);
  }
  return typeof error;
}

function errorMessage(error) {
  if (error && typeof error === 'object') {
    if ('message' in error && error.message !== undefined) {
      return String(error.message);
    }
    try {
      return String(error);
    } catch {
      return Object.prototype.toString.call(error);
    }
  }
  try {
    return String(error);
  } catch {
    return '<valor nao convertivel>';
  }
}

function fail(phase, error) {
  if (result.status === 'fail') {
    return;
  }
  result.status = 'fail';
  result.phase = phase;
  result.name = errorName(error);
  let message = errorMessage(error);
  if (message.length > 1200) {
    message = message.slice(0, 1200) + '...';
  }
  result.message = message;
}

function finish() {
  const line = 'T262_RESULT:' + JSON.stringify(result) + '\n';
  fs.writeSync(1, line);
  process.exit(0);
}

function makeHostApi(context, state) {
  const globalObject = vm.runInContext('globalThis', context);
  Object.defineProperty(globalObject, 'print', {
    value: (msg) => {
      const text = String(msg);
      if (text === 'Test262:AsyncTestComplete') {
        state.settled = true;
        state.complete = true;
        state.resolve();
      } else if (text.startsWith('Test262:AsyncTestFailure:')) {
        state.settled = true;
        state.failure = text.slice('Test262:AsyncTestFailure:'.length);
        state.resolve();
      }
    },
    writable: true,
    configurable: true,
    enumerable: false,
  });

  const host262 = {
    global: globalObject,
    evalScript(code) {
      return new vm.Script(String(code), { filename: 'test262-eval.js' }).runInContext(context);
    },
    createRealm() {
      return createRealm().host262;
    },
    detachArrayBuffer(buffer) {
      if (buffer && typeof buffer.transfer === 'function') {
        buffer.transfer();
        return;
      }
      structuredClone(buffer, { transfer: [buffer] });
    },
    gc() {
      if (typeof globalThis.gc !== 'function') {
        throw new Error('gc indisponivel');
      }
      globalThis.gc();
    },
  };
  Object.defineProperty(globalObject, '$262', {
    value: host262,
    writable: true,
    configurable: true,
    enumerable: false,
  });
  return host262;
}

function createRealm() {
  const context = vm.createContext({});
  const state = { settled: false, complete: false, failure: null, resolve: () => {} };
  const host262 = makeHostApi(context, state);
  return { context, host262, state };
}

const pathOf = (p) => p.replace(/\\/g, '/');

async function main() {
  const { context, state } = createRealm();
  state.promise = new Promise((resolve) => {
    state.resolve = resolve;
  });

  if (!job.raw) {
    const files = ['assert.js', 'sta.js'];
    if (job.async) {
      files.push('doneprintHandle.js');
    }
    for (const include of job.includes || []) {
      files.push(include);
    }
    for (const file of files) {
      const source = fs.readFileSync(path.join(job.harnessDir, file), 'utf8');
      new vm.Script(source, { filename: file }).runInContext(context);
    }
  }

  const source = fs.readFileSync(job.testFile, 'utf8');

  if (job.module) {
    const cache = new Map();
    const identifier = pathOf(job.testFile);
    const initializeImportMeta = (meta) => {
      meta.url = pathToFileURL(identifier).href;
    };
    let root;
    try {
      root = new vm.SourceTextModule(source, {
        context,
        identifier,
        initializeImportMeta,
      });
      cache.set(identifier, root);
    } catch (error) {
      fail('parse', error);
      finish();
      return;
    }
    const linker = async (specifier, referencingModule) => {
      if (!specifier.startsWith('./')) {
        throw new Error('module specifier nao suportado: ' + specifier);
      }
      const resolved = pathOf(path.resolve(path.dirname(referencingModule.identifier), specifier));
      if (cache.has(resolved)) {
        return cache.get(resolved);
      }
      const dependencySource = fs.readFileSync(resolved, 'utf8');
      const mod = new vm.SourceTextModule(dependencySource, {
        context,
        identifier: resolved,
        initializeImportMeta: (meta) => {
          meta.url = pathToFileURL(resolved).href;
        },
      });
      cache.set(resolved, mod);
      return mod;
    };
    try {
      await root.link(linker);
    } catch (error) {
      fail('resolution', error);
      finish();
      return;
    }
    try {
      await root.evaluate();
    } catch (error) {
      fail('runtime', error);
      finish();
      return;
    }
  } else {
    let code = source;
    if (job.strict) {
      code = '"use strict";\n' + code;
    }
    let script;
    try {
      script = new vm.Script(code, { filename: pathOf(job.testFile) });
    } catch (error) {
      fail('parse', error);
      finish();
      return;
    }
    try {
      script.runInContext(context);
    } catch (error) {
      fail('runtime', error);
      finish();
      return;
    }
  }

  if (job.async && result.status === 'pass') {
    const timeoutMs = job.timeoutMs || 5000;
    let timer;
    const timeout = new Promise((resolve) => {
      timer = setTimeout(() => resolve('timeout'), timeoutMs);
    });
    const outcome = await Promise.race([
      state.promise.then(() => (state.complete ? 'complete' : 'failure')),
      timeout,
    ]);
    clearTimeout(timer);
    if (outcome === 'timeout') {
      fail('runtime', new Error('timeout aguardando $DONE'));
    } else if (outcome === 'failure') {
      fail('runtime', new Error(state.failure || 'Test262:AsyncTestFailure'));
    } else if (!state.settled) {
      fail('runtime', new Error('$DONE nao chamado'));
    }
  }

  finish();
}

main().catch((error) => {
  fail('runtime', error);
  finish();
});
