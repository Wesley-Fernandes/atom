#!/usr/bin/env node
// Sincroniza o campo Status dos cards do GitHub Project ATOM com as
// checkboxes de docs/tasks/fase-*.md.
//
// Uso: cargo xtask project sync [--dry-run]
//
// Token: GH_TOKEN/GITHUB_TOKEN, `gh auth token` ou git credential helper.
// Projeto: ATOM_PROJECT_ID ou ATOM_PROJECT_OWNER/ATOM_PROJECT_REPO/ATOM_PROJECT_NUMBER
// (padrão: Wesley-Fernandes/atom #5).

import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const TASKS_DIR = path.join(ROOT, 'docs', 'tasks');
const API_URL = 'https://api.github.com/graphql';

const rawArgs = process.argv.slice(2);
const dryRun = rawArgs.includes('--dry-run');
const unknownArgs = rawArgs.filter((arg) => arg !== '--dry-run');
if (unknownArgs.length > 0) {
  console.error(`opção desconhecida para project sync: ${unknownArgs[0]}`);
  console.error('uso: cargo xtask project sync [--dry-run]');
  process.exit(2);
}

class FatalError extends Error {}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function getToken() {
  if (process.env.GH_TOKEN) return process.env.GH_TOKEN;
  if (process.env.GITHUB_TOKEN) return process.env.GITHUB_TOKEN;

  const candidates = [];
  if (process.env.GH_BIN) candidates.push(process.env.GH_BIN);
  candidates.push('gh');
  if (process.platform === 'win32' && process.env.LOCALAPPDATA) {
    candidates.push(
      path.join(process.env.LOCALAPPDATA, 'Temp', 'opencode', 'gh-cli', 'bin', 'gh.exe'),
    );
  }
  for (const bin of candidates) {
    try {
      const token = execFileSync(bin, ['auth', 'token'], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
        timeout: 10000,
      }).trim();
      if (token) return token;
    } catch {
      // tenta o próximo
    }
  }

  try {
    const out = execFileSync('git', ['credential', 'fill'], {
      cwd: ROOT,
      input: 'protocol=https\nhost=github.com\n\n',
      encoding: 'utf8',
      env: { ...process.env, GIT_TERMINAL_PROMPT: '0' },
      stdio: ['pipe', 'pipe', 'ignore'],
      timeout: 15000,
    });
    const match = out.match(/^password=(.+)$/m);
    if (match && match[1].trim()) return match[1].trim();
  } catch {
    // sem credential helper
  }

  throw new FatalError(
    'token do GitHub não encontrado: defina GH_TOKEN, rode `gh auth login` ou configure o git credential helper',
  );
}

function loadTasks() {
  const files = readdirSync(TASKS_DIR)
    .filter((file) => /^fase-\d+-.*\.md$/.test(file))
    .sort((a, b) => parseInt(a.match(/^fase-(\d+)/)[1], 10) - parseInt(b.match(/^fase-(\d+)/)[1], 10));
  if (files.length === 0) throw new FatalError('nenhum arquivo docs/tasks/fase-*.md encontrado');

  const tasks = [];
  const seen = new Set();
  for (const file of files) {
    const phase = parseInt(file.match(/^fase-(\d+)/)[1], 10);
    const lines = readFileSync(path.join(TASKS_DIR, file), 'utf8').split(/\r?\n/);
    for (let index = 0; index < lines.length; index++) {
      const match = lines[index].match(/^- \[([ xX])\] \*\*([A-Z]+-\d+)\*\*\s*(.*)$/);
      if (!match) continue;
      const id = match[2];
      if (seen.has(id)) {
        throw new FatalError(`tarefa duplicada: ${id} (${file}:${index + 1})`);
      }
      seen.add(id);
      tasks.push({
        id,
        phase,
        file,
        done: match[1].toLowerCase() === 'x',
        title: match[3].trim(),
      });
    }
  }
  if (tasks.length === 0) throw new FatalError('nenhuma tarefa encontrada em docs/tasks');
  return tasks;
}

function makeClient(token) {
  return async function gql(query, variables) {
    let lastError = null;
    for (let attempt = 1; attempt <= 4; attempt++) {
      try {
        const response = await fetch(API_URL, {
          method: 'POST',
          headers: {
            Authorization: `Bearer ${token}`,
            'Content-Type': 'application/json',
            'User-Agent': 'atom-xtask-project-sync',
          },
          body: JSON.stringify({ query, variables }),
        });
        if (response.status === 401) {
          throw new FatalError('token do GitHub inválido ou expirado');
        }
        const json = await response.json().catch(() => null);
        if (!json) throw new Error(`resposta inválida do GitHub (HTTP ${response.status})`);
        if (Array.isArray(json.errors) && json.errors.length > 0) {
          const message = json.errors.map((error) => error.message).join('; ');
          if (/missing required scopes|requires one of the following scopes/i.test(message)) {
            throw new FatalError(
              `token sem escopo de Projects: rode \`gh auth refresh -h github.com -s project\` (${message})`,
            );
          }
          if (/rate limit/i.test(message) && attempt < 4) {
            lastError = new Error(message);
            await sleep(3000 * attempt);
            continue;
          }
          throw new FatalError(`GraphQL: ${message}`);
        }
        return json.data;
      } catch (error) {
        if (error instanceof FatalError) throw error;
        lastError = error;
        if (attempt < 4) {
          await sleep(1500 * attempt);
          continue;
        }
        throw error;
      }
    }
    throw lastError ?? new Error('falha desconhecida no GraphQL');
  };
}

async function resolveProject(gql) {
  const explicit = process.env.ATOM_PROJECT_ID;
  if (explicit) return { id: explicit, title: explicit };
  const owner = process.env.ATOM_PROJECT_OWNER || 'Wesley-Fernandes';
  const name = process.env.ATOM_PROJECT_REPO || 'atom';
  const number = parseInt(process.env.ATOM_PROJECT_NUMBER || '5', 10);
  const data = await gql(
    `query($owner: String!, $name: String!, $number: Int!) {
      repository(owner: $owner, name: $name) {
        projectV2(number: $number) { id title }
      }
    }`,
    { owner, name, number },
  );
  const project = data && data.repository && data.repository.projectV2;
  if (!project) {
    throw new FatalError(`project #${number} não encontrado em ${owner}/${name}; defina ATOM_PROJECT_ID`);
  }
  return project;
}

const FIELDS_QUERY = `
query($id: ID!) {
  node(id: $id) {
    ... on ProjectV2 {
      id
      title
      field(name: "Status") {
        ... on ProjectV2SingleSelectField {
          id
          options { id name }
        }
      }
    }
  }
}`;

const ITEMS_QUERY = `
query($id: ID!, $cursor: String) {
  node(id: $id) {
    ... on ProjectV2 {
      items(first: 100, after: $cursor) {
        nodes {
          id
          content { ... on DraftIssue { title } ... on Issue { title } }
          fieldValues(first: 20) {
            nodes {
              ... on ProjectV2ItemFieldSingleSelectValue {
                name
                field { ... on ProjectV2SingleSelectField { name } }
              }
            }
          }
        }
        pageInfo { hasNextPage endCursor }
      }
    }
  }
}`;

const UPDATE_QUERY = `
mutation($projectId: ID!, $itemId: ID!, $fieldId: ID!, $optionId: String!) {
  updateProjectV2ItemFieldValue(input: {
    projectId: $projectId,
    itemId: $itemId,
    fieldId: $fieldId,
    value: { singleSelectOptionId: $optionId }
  }) {
    projectV2Item { id }
  }
}`;

async function listItems(gql, projectId) {
  const items = [];
  let cursor = null;
  for (;;) {
    const data = await gql(ITEMS_QUERY, { id: projectId, cursor });
    const node = data && data.node;
    if (!node) throw new FatalError('projeto não encontrado (confira ATOM_PROJECT_ID)');
    items.push(...((node.items && node.items.nodes) || []));
    if (!node.items || !node.items.pageInfo || !node.items.pageInfo.hasNextPage) break;
    cursor = node.items.pageInfo.endCursor;
  }
  return items;
}

function itemTaskId(item) {
  const title = (item.content && item.content.title) || '';
  const match = title.match(/^([A-Z]+-\d+)\b/);
  return match ? match[1] : null;
}

function itemStatus(item) {
  for (const value of (item.fieldValues && item.fieldValues.nodes) || []) {
    if (value && value.field && value.field.name === 'Status') return value.name || '';
  }
  return '';
}

async function pool(list, worker, concurrency) {
  let index = 0;
  const runners = Array.from({ length: concurrency }, async () => {
    while (index < list.length) {
      const item = list[index++];
      await worker(item);
    }
  });
  await Promise.all(runners);
}

async function main() {
  const tasks = loadTasks();
  const token = getToken();
  const gql = makeClient(token);

  const project = await resolveProject(gql);
  const fieldsData = await gql(FIELDS_QUERY, { id: project.id });
  const node = fieldsData && fieldsData.node;
  if (!node) throw new FatalError('projeto não encontrado (confira ATOM_PROJECT_ID)');
  const statusField = node.field;
  if (!statusField || !statusField.id) throw new FatalError('campo "Status" não encontrado no projeto');
  const optionId = Object.fromEntries((statusField.options || []).map((option) => [option.name, option.id]));
  if (!optionId.Todo || !optionId.Done) {
    throw new FatalError('opções "Todo" e "Done" ausentes no campo Status do projeto');
  }

  const items = await listItems(gql, project.id);
  const itemsByTask = new Map();
  for (const item of items) {
    const id = itemTaskId(item);
    if (id && !itemsByTask.has(id)) itemsByTask.set(id, item);
  }

  const missing = [];
  const changes = [];
  let unchanged = 0;
  for (const task of tasks) {
    const item = itemsByTask.get(task.id);
    if (!item) {
      missing.push(task.id);
      continue;
    }
    const current = itemStatus(item);
    let desired = current;
    if (task.done) {
      desired = 'Done';
    } else if (current === '' || current === 'Done') {
      desired = 'Todo';
    }
    if (desired !== current) {
      changes.push({ id: task.id, itemId: item.id, from: current || '(vazio)', to: desired });
    } else {
      unchanged++;
    }
  }

  const doneCount = tasks.filter((task) => task.done).length;
  console.log(`projeto: ${node.title || project.title || project.id} (${items.length} cards)`);
  console.log(`tarefas: ${tasks.length} (${doneCount} concluídas, ${tasks.length - doneCount} pendentes)`);
  if (missing.length > 0) {
    console.log(`sem card: ${missing.length} (${missing.join(', ')})`);
  }

  if (changes.length === 0) {
    console.log(dryRun ? '[dry-run] nenhuma alteração pendente' : 'project: em dia (0 alterações)');
  } else {
    for (const change of changes) {
      console.log(`${dryRun ? '[dry-run] ' : ''}${change.id}: ${change.from} -> ${change.to}`);
    }
    const failures = [];
    if (!dryRun) {
      await pool(
        changes,
        async (change) => {
          try {
            await gql(UPDATE_QUERY, {
              projectId: project.id,
              itemId: change.itemId,
              fieldId: statusField.id,
              optionId: optionId[change.to],
            });
          } catch (error) {
            failures.push(`${change.id}: ${error.message}`);
          }
        },
        4,
      );
    }
    const applied = dryRun ? 0 : changes.length - failures.length;
    console.log(
      dryRun
        ? `[dry-run] alterações pendentes: ${changes.length}`
        : `project: ${applied} alteração(ões) aplicada(s), ${unchanged} card(s) já em dia`,
    );
    if (failures.length > 0) {
      for (const failure of failures) console.error(`falha: ${failure}`);
      process.exitCode = 1;
    }
  }
  if (missing.length > 0) process.exitCode = 1;
}

main().catch((error) => {
  console.error(`project sync: ${error.message}`);
  process.exit(1);
});
