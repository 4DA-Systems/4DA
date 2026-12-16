// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/**
 * Public records that carry a credential SHAPE in their published text.
 *
 * The conformance corpus holds OSV records byte for byte as api.osv.dev serves
 * them (src-tauri/tests/conformance/README.md). Two advisories about JWT
 * libraries print an example key and an example token in their own text, so
 * the public-readiness audit reported them as secrets and exited 1 on every
 * run, which is how a gate stops being read.
 *
 * An entry exempts ONE file at ONE content: the sha256 of its bytes (line ends
 * as LF). Any change to the file ends the exemption, so a real key added to a
 * pinned file is reported like any other. A path-wide exemption would not do
 * that. Add an entry only for a record that is public as it stands, and say
 * where it is published.
 */
const crypto = require('crypto');

const PINNED_PUBLIC_RECORDS = {
  'src-tauri/tests/conformance/osv/GHSA-ffqj-6fqr-9h24.json': {
    sha256: 'dad2d2d129ffcca4b08182b8146d68ec3c9482e24dddf0014c73963dd1b94ad7',
    reason: 'OSV record for PyJWT as api.osv.dev serves it: the advisory text prints an example EC private key',
  },
  'src-tauri/tests/conformance/osv/GHSA-h395-gr6q-cpjc.json': {
    sha256: '932f3bd379f6a4ced2adbab939a245e4c38f80dd636c2010bbb1369620ad489f',
    reason: 'OSV record for jsonwebtoken as api.osv.dev serves it: the advisory text prints an example JWT',
  },
};

/** The sha256 of a text file's content with line ends as LF (what git stores for these files). */
function contentSha256(content) {
  return crypto.createHash('sha256').update(String(content).replace(/\r\n/g, '\n'), 'utf8').digest('hex');
}

/** True only when `file` is pinned AND `content` is exactly the pinned content. */
function isPinnedPublicRecord(file, content, pins = PINNED_PUBLIC_RECORDS) {
  const pin = pins[String(file).replace(/\\/g, '/')];
  return Boolean(pin) && contentSha256(content) === pin.sha256;
}

module.exports = { PINNED_PUBLIC_RECORDS, contentSha256, isPinnedPublicRecord };
