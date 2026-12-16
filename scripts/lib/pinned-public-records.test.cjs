// SPDX-License-Identifier: FSL-1.1-Apache-2.0
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const { PINNED_PUBLIC_RECORDS, contentSha256, isPinnedPublicRecord } = require('./pinned-public-records.cjs');
const { SECRET_PATTERNS, looksLikePlaceholder } = require('./secret-patterns.cjs');

const ROOT = path.resolve(__dirname, '..', '..');
const read = (file) => fs.readFileSync(path.join(ROOT, file), 'utf8');

test('every pinned record exists, is an OSV record named by its file, and has the pinned content', () => {
  for (const [file, pin] of Object.entries(PINNED_PUBLIC_RECORDS)) {
    const content = read(file);
    assert.equal(contentSha256(content), pin.sha256, `${file} changed: re-read it before pinning it again`);
    assert.equal(JSON.parse(content).id, path.basename(file, '.json'));
    assert.ok(pin.reason.length > 20, `${file} needs a reason that says where it is published`);
    assert.equal(isPinnedPublicRecord(file, content), true);
  }
});

test('a pinned record still trips a credential pattern, so the pin is what exempts it', () => {
  for (const file of Object.keys(PINNED_PUBLIC_RECORDS)) {
    const content = read(file);
    const hit = SECRET_PATTERNS.some(({ regex }) => {
      const m = content.match(regex);
      return m && !looksLikePlaceholder(m[0]);
    });
    assert.equal(hit, true, `${file} no longer matches a credential pattern: remove its pin`);
  }
});

test('any change to a pinned file ends the exemption', () => {
  const [file] = Object.keys(PINNED_PUBLIC_RECORDS);
  const content = read(file);
  assert.equal(isPinnedPublicRecord(file, `${content} `), false);
  assert.equal(isPinnedPublicRecord(file, content.replace('"id"', '"id" ')), false);
});

test('the same bytes under another path are not exempt, and CRLF line ends do not break a pin', () => {
  const [file] = Object.keys(PINNED_PUBLIC_RECORDS);
  const content = read(file);
  assert.equal(isPinnedPublicRecord('src/anything.json', content), false);
  assert.equal(isPinnedPublicRecord(file.replace(/\//g, '\\'), content.replace(/\n/g, '\r\n')), true);
});
