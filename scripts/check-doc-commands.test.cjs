'use strict';
// Until December 2026 docs/API_REFERENCE.md showed invoke() calls for 40 commands, 26 of which the
// app never registered. This test reads the commands the app does register and fails when a page
// under docs/ (or the README) shows a call to any other.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');

/** Names inside the `generate_handler![ ... ]` list of a lib.rs text. */
function registeredCommands(libRs) {
  const open = libRs.indexOf('generate_handler![');
  assert.ok(open >= 0, 'generate_handler! not found in src-tauri/src/lib.rs');
  let depth = 0;
  let end = -1;
  for (let i = libRs.indexOf('[', open); i < libRs.length; i++) {
    if (libRs[i] === '[') depth++;
    else if (libRs[i] === ']' && --depth === 0) { end = i; break; }
  }
  assert.ok(end > open, 'generate_handler! list is not closed');
  const names = new Set();
  for (const line of libRs.slice(open, end).split('\n')) {
    const m = /^\s*(?:[a-z_0-9]+::)*([a-z_0-9]+),?\s*(?:\/\/.*)?$/.exec(line);
    if (m) names.add(m[1]);
  }
  return names;
}

/** Command names a markdown text calls with invoke('name' ...). */
function invokedCommands(markdown) {
  return [...new Set([...markdown.matchAll(/invoke\(\s*['"`]([a-z_0-9]+)['"`]/g)].map((m) => m[1]))];
}

function markdownFiles(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== 'private' && entry.name !== 'node_modules') markdownFiles(full, out);
    } else if (entry.name.endsWith('.md')) out.push(full);
  }
  return out;
}

const registered = registeredCommands(fs.readFileSync(path.join(ROOT, 'src-tauri', 'src', 'lib.rs'), 'utf8'));

test('the command list is read from lib.rs', () => {
  assert.ok(registered.size > 300, `only ${registered.size} commands parsed: the parser no longer matches lib.rs`);
  assert.ok(registered.has('get_settings'));
});

test('the check tells a registered command from one that was only ever documented', () => {
  const page = "invoke('get_settings')\ninvoke('get_api_key', { provider })\ninvoke(\"run_analysis\", { source })";
  assert.deepEqual(invokedCommands(page).filter((n) => !registered.has(n)), ['get_api_key', 'run_analysis']);
});

test('no page under docs/ shows a call to a command the app does not register', () => {
  const files = [...markdownFiles(path.join(ROOT, 'docs')), path.join(ROOT, 'README.md'), path.join(ROOT, 'CONTRIBUTING.md')];
  const problems = [];
  for (const file of files) {
    if (!fs.existsSync(file)) continue;
    const missing = invokedCommands(fs.readFileSync(file, 'utf8')).filter((n) => !registered.has(n));
    if (missing.length) problems.push(`${path.relative(ROOT, file)}: ${missing.join(', ')}`);
  }
  assert.deepEqual(problems, []);
});
