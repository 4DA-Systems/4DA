'use strict';
// docs/CONFIGURATION.md is the public reference for settings.json. Until December 2026 it
// described blocks and keys the app never read, and gave the wrong folder on every system.
// These tests tie the page to the Rust structs that are the file's schema, in both
// directions, so the page cannot drift back.
//
// Known limit: "is documented" means the field's name appears in backticks somewhere on the
// page. A new field that shares its name with a documented one (`enabled`) passes unnoticed.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const read = (rel) => fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');

const TYPES = 'src-tauri/src/settings/types.rs';
const DIGEST = 'src-tauri/src/digest.rs';

// settings.json path -> the struct that is its schema. `usage` is left out on purpose: it is
// read from older files and never written, and the page says so.
const SCHEMA = {
  '': [TYPES, 'Settings'],
  llm: [TYPES, 'LLMProvider'],
  rerank: [TYPES, 'RerankConfig'],
  llm_limits: [TYPES, 'LlmLimitsConfig'],
  monitoring: [TYPES, 'MonitoringConfig'],
  serendipity: [TYPES, 'SerendipityConfig'],
  feed_composition: [TYPES, 'FeedCompositionConfig'],
  license: [TYPES, 'LicenseConfig'],
  locale: [TYPES, 'LocaleConfig'],
  translation: [TYPES, 'TranslationConfig'],
  network: [TYPES, 'NetworkConfig'],
  privacy: [TYPES, 'PrivacyConfig'],
  digest: [DIGEST, 'DigestConfig'],
  'digest.smtp': [DIGEST, 'SmtpConfig'],
  team_relay: ['src-tauri/src/team_sync_types.rs', 'TeamRelayConfig'],
};

/** Field names of `pub struct <name> { ... }` in a Rust source text. */
function structFields(source, name) {
  const lines = source.split('\n');
  const start = lines.findIndex((l) => l.startsWith(`pub struct ${name} {`));
  if (start < 0) return null;
  const fields = [];
  for (let i = start + 1; i < lines.length && lines[i] !== '}'; i++) {
    const m = /^ {4}pub ([a-z][a-z0-9_]*):/.exec(lines[i]);
    if (m) fields.push(m[1]);
  }
  return fields;
}

function schemaFields(key) {
  const [file, name] = SCHEMA[key];
  const fields = structFields(read(file), name);
  assert.ok(fields && fields.length > 0, `struct ${name} not found in ${file}: update SCHEMA in this test`);
  return fields;
}

/** Every fenced json block of a markdown text, parsed. */
function jsonBlocks(markdown) {
  const blocks = [];
  const re = /```json\n([\s\S]*?)```/g;
  let m;
  while ((m = re.exec(markdown)) !== null) blocks.push(JSON.parse(m[1]));
  return blocks;
}

/** The text of one `## ` section, heading included. */
function section(markdown, heading) {
  const start = markdown.indexOf(`\n## ${heading}\n`);
  assert.ok(start >= 0, `section "${heading}" is missing from the page`);
  const next = markdown.indexOf('\n## ', start + 1);
  return markdown.slice(start, next < 0 ? undefined : next);
}

const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

/** Problems with the keys of the page's json blocks, as text. Exported for the self-test. */
function undocumentedKeyProblems(markdown) {
  const problems = [];
  const check = (obj, at) => {
    if (!(at in SCHEMA)) {
      problems.push(`"${at}" is shown as a block but this test knows no struct for it`);
      return;
    }
    const fields = schemaFields(at);
    for (const [key, value] of Object.entries(obj)) {
      const here = at ? `${at}.${key}` : key;
      if (!fields.includes(key)) problems.push(`"${here}" is not a field of ${SCHEMA[at][1]}`);
      else if (isObject(value)) check(value, here);
    }
  };
  for (const block of jsonBlocks(markdown)) check(block, '');
  return problems;
}

const mentions = (markdown, field) =>
  new RegExp('`(?:[a-z_]+\\.)?' + field + '(?:`|\\.)').test(markdown);

function rustSources(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) rustSources(full, out);
    else if (entry.name.endsWith('.rs')) out.push(fs.readFileSync(full, 'utf8'));
  }
  return out;
}

const DOC = 'docs/CONFIGURATION.md';

test('every key in the page\'s json blocks is a field the app reads', () => {
  assert.deepEqual(undocumentedKeyProblems(read(DOC)), []);
});

test('every settings field is named on the page', () => {
  const doc = read(DOC);
  const missing = [];
  for (const key of Object.keys(SCHEMA)) {
    for (const field of schemaFields(key)) {
      if (!mentions(doc, field)) missing.push(key ? `${key}.${field}` : field);
    }
  }
  assert.deepEqual(missing, [], 'add these settings to docs/CONFIGURATION.md');
});

test('the key check rejects the page as it was before December 2026', () => {
  const old = [
    '```json', '{ "anthropic_api_key": "sk-ant-..." }', '```',
    '```json', '{ "sources": { "hackernews": { "enabled": true, "fetch_interval_secs": 300 } } }', '```',
    '```json', '{ "jobs": { "source_fetch_interval_mins": 5 } }', '```',
    '```json', '{ "digest": { "enabled": false, "schedule": "daily", "time": "09:00" } }', '```',
  ].join('\n');
  assert.deepEqual(undocumentedKeyProblems(old), [
    '"anthropic_api_key" is not a field of Settings',
    '"sources" is not a field of Settings',
    '"jobs" is not a field of Settings',
    '"digest.schedule" is not a field of DigestConfig',
    '"digest.time" is not a field of DigestConfig',
  ]);
});

test('every environment variable on the page is one the code reads', () => {
  const env = section(read(DOC), 'Environment variables');
  const names = [...new Set(env.match(/`[A-Z][A-Z0-9_]{3,}`/g).map((t) => t.slice(1, -1)))];
  assert.ok(names.length >= 6, 'the environment table lost its rows');
  const sources = rustSources(path.join(ROOT, 'src-tauri', 'src'));
  const missing = names.filter((name) => {
    // RUST_LOG is read by tracing's EnvFilter, not by name.
    const needle = name === 'RUST_LOG' ? 'EnvFilter::try_from_default_env' : `"${name}"`;
    return !sources.some((s) => s.includes(needle));
  });
  assert.deepEqual(missing, []);
});

test('the keys the page says are not read are still not read', () => {
  const gone = section(read(DOC), 'Keys this page used to list');
  const names = [...new Set(gone.match(/`[A-Za-z_]+`/g).map((t) => t.slice(1, -1)))];
  const settings = schemaFields('');
  assert.deepEqual(names.filter((n) => settings.includes(n)), []);
  const sources = rustSources(path.join(ROOT, 'src-tauri', 'src'));
  assert.equal(sources.some((s) => s.includes('FDD_LOG_LEVEL')), false);
});

test('the data folder on the page is the one the code resolves', () => {
  const code = read('src-tauri/src/runtime_paths.rs');
  assert.match(code, /join\("com\.4da\.app"\)\s*\.join\("data"\)/, 'runtime_paths.rs changed: re-check the paths in the docs');
  assert.match(code, /join\("4da"\)\s*\.join\("data"\)/, 'runtime_paths.rs changed: re-check the paths in the docs');
  const doc = read(DOC);
  for (const p of [
    '%APPDATA%\\com.4da.app\\data\\settings.json',
    '~/Library/Application Support/com.4da.app/data/settings.json',
    '~/.local/share/4da/data/settings.json',
  ]) {
    assert.ok(doc.includes(p), `docs/CONFIGURATION.md must give ${p}`);
  }
  // Folders 4DA never used, which three pages gave until December 2026.
  const wrong = ['%APPDATA%\\4da\\', 'Application Support/4da/', '~/.config/4da', '~/Library/Logs/4da', '~/.local/share/4da/logs'];
  for (const file of [DOC, 'docs/SETUP-GUIDE.md', 'LINUX.md']) {
    const text = read(file);
    assert.deepEqual(wrong.filter((w) => text.includes(w)), [], `${file} names a folder 4DA does not use`);
  }
});
