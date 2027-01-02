// SPDX-License-Identifier: FSL-1.1-Apache-2.0

const assert = require('node:assert/strict');
const test = require('node:test');

const { parseWrittenCount, decide, servedPath, auditUrls, auditSecurityTxt, auditOutsideLoads } = require('./verify-site-build.cjs');

/** A built page with the head tags the audit reads. */
function page(rel, { canonical, ogUrl, noindex } = {}) {
  const head = [
    canonical ? `<link rel="canonical" href="${canonical}">` : '',
    ogUrl ? `<meta property="og:url" content="${ogUrl}">` : '',
    noindex ? '<meta name="robots" content="noindex">' : '',
  ].join('\n');
  return { rel, html: `<!doctype html><html><head>${head}</head><body></body></html>` };
}

function sitemap(...locs) {
  return `<?xml version="1.0"?><urlset>${locs.map((l) => `<url><loc>${l}</loc></url>`).join('')}</urlset>`;
}

test('parseWrittenCount reads the Eleventy summary line', () => {
  assert.equal(parseWrittenCount('[11ty] Copied 22 Wrote 128 files in 1.31 seconds (v3.1.8)'), 128);
  assert.equal(parseWrittenCount('[11ty] Wrote 1 file in 0.2 seconds'), 1);
});

test('parseWrittenCount reports 0 for the dry-run line that used to pass the hook', () => {
  assert.equal(parseWrittenCount('[11ty] Wrote 0 files in 1.83 seconds (v3.1.8)'), 0);
});

test('parseWrittenCount returns null when there is no summary line', () => {
  assert.equal(parseWrittenCount('npm warn exec The following package was not found'), null);
});

test('decide builds whenever the locked deps are installed', () => {
  assert.equal(decide({ depsInstalled: true, siteChanged: false }), 'build');
  assert.equal(decide({ depsInstalled: true, siteChanged: true }), 'build');
});

test('decide installs before building only when the push touches site/', () => {
  assert.equal(decide({ depsInstalled: false, siteChanged: true }), 'install-then-build');
  assert.equal(decide({ depsInstalled: false, siteChanged: false }), 'skip');
});

test('servedPath gives the form Cloudflare Pages answers 200 at', () => {
  assert.equal(servedPath('index.html'), '/');
  assert.equal(servedPath('download/index.html'), '/download/');
  assert.equal(servedPath('docs/install/index.html'), '/docs/install/');
  assert.equal(servedPath('signal.html'), '/signal');
  assert.equal(servedPath('signal/success.html'), '/signal/success');
});

test('auditUrls accepts pages that name the URL they are served at', () => {
  const pages = [
    page('index.html', { canonical: 'https://4da.ai', ogUrl: 'https://4da.ai' }),
    page('download/index.html', { canonical: 'https://4da.ai/download/', ogUrl: 'https://4da.ai/download/' }),
    page('signal.html', { canonical: 'https://4da.ai/signal', ogUrl: 'https://4da.ai/signal' }),
    page('404.html', { noindex: true }),
  ];
  const locs = sitemap('https://4da.ai/', 'https://4da.ai/download/', 'https://4da.ai/signal');
  assert.deepEqual(auditUrls(pages, locs), []);
});

test('auditUrls rejects the redirecting form as a canonical or og:url (the 2026-12-14 finding)', () => {
  const problems = auditUrls(
    [page('download/index.html', { canonical: 'https://4da.ai/download', ogUrl: 'https://4da.ai/download' })],
    null,
  );
  assert.equal(problems.length, 2);
  assert.match(problems[0], /download\/index\.html: canonical is https:\/\/4da\.ai\/download, which this site does not serve/);
  assert.match(problems[1], /og:url/);
});

test('auditUrls rejects a slash added to a page built as a single file', () => {
  const problems = auditUrls([page('signal.html', { canonical: 'https://4da.ai/signal/' })], null);
  assert.equal(problems.length, 1);
});

test('auditUrls rejects an indexable page whose canonical is another page', () => {
  const problems = auditUrls(
    [
      page('download/index.html', { canonical: 'https://4da.ai/download/' }),
      page('mcp/index.html', { canonical: 'https://4da.ai/download/' }),
    ],
    null,
  );
  assert.equal(problems.length, 1);
  assert.match(problems[0], /mcp\/index\.html: canonical is https:\/\/4da\.ai\/download\/, another page/);
});

test('auditUrls lets a noindex redirect page point at the page it redirects to', () => {
  const pages = [
    page('download/index.html', { canonical: 'https://4da.ai/download/' }),
    page('download/win/index.html', { canonical: 'https://4da.ai/download/', noindex: true }),
  ];
  assert.deepEqual(auditUrls(pages, null), []);
});

test('auditUrls reads the canonical whatever order its attributes are in', () => {
  const html = '<head><link href="https://4da.ai/mcp" rel="canonical"></head>';
  assert.equal(auditUrls([{ rel: 'mcp/index.html', html }], null).length, 1);
});

test('auditUrls rejects sitemap entries that redirect, do not exist or are noindex', () => {
  const pages = [
    page('mcp/index.html', { canonical: 'https://4da.ai/mcp/' }),
    page('scan/index.html', { canonical: 'https://4da.ai/scan/' }),
    page('activate.html', { canonical: 'https://4da.ai/activate', noindex: true }),
  ];
  const problems = auditUrls(
    pages,
    sitemap('https://4da.ai/mcp', 'https://4da.ai/scan/', 'https://4da.ai/pricing', 'https://4da.ai/activate'),
  );
  assert.equal(problems.length, 3);
  assert.match(problems[0], /sitemap\.xml: https:\/\/4da\.ai\/mcp is not a URL this site serves/);
  assert.match(problems[1], /https:\/\/4da\.ai\/pricing is not a URL this site serves/);
  assert.match(problems[2], /https:\/\/4da\.ai\/activate is marked noindex/);
});

const securityTxt = (expires) => `Contact: mailto:security@4da.ai\n${expires ? `Expires: ${expires}\n` : ''}`;
const at = (iso) => new Date(iso);

test('auditSecurityTxt accepts an Expires time that is ahead by less than a year', () => {
  assert.deepEqual(auditSecurityTxt(securityTxt('2027-12-01T00:00:00Z'), at('2026-12-15T00:00:00Z')), {
    problems: [],
    warnings: [],
  });
});

test('auditSecurityTxt warns in the last 30 days and fails once the time has passed', () => {
  const soon = auditSecurityTxt(securityTxt('2027-12-01T00:00:00Z'), at('2027-11-10T00:00:00Z'));
  assert.deepEqual(soon.problems, []);
  assert.match(soon.warnings[0], /expires in 21 day\(s\)/);

  const passed = auditSecurityTxt(securityTxt('2027-12-01T00:00:00Z'), at('2027-12-01T00:00:01Z'));
  assert.match(passed.problems[0], /security\.txt expired on 2027-12-01T00:00:00Z/);
});

test('auditSecurityTxt rejects a missing, unreadable or too-distant Expires, and a missing Contact', () => {
  const now = at('2026-12-15T00:00:00Z');
  assert.match(auditSecurityTxt(securityTxt(null), now).problems[0], /no readable Expires/);
  assert.match(auditSecurityTxt(securityTxt('next-year'), now).problems[0], /no readable Expires/);
  assert.match(auditSecurityTxt(securityTxt('2029-01-01T00:00:00Z'), now).problems[0], /more than a year ahead/);
  assert.match(auditSecurityTxt('Expires: 2027-12-01T00:00:00Z\n', now).problems[0], /no Contact line/);
});

const built = (body, rel = 'index.html') => [{ rel, text: `<!doctype html><html><head>${body}</head></html>` }];

test('auditOutsideLoads names each other host once, with the pages that load from it', () => {
  const fonts = '<link href="https://fonts.googleapis.com/css2?family=Inter" rel="stylesheet">';
  assert.deepEqual(auditOutsideLoads([...built(fonts), ...built(fonts, 'signal.html')]), [
    'index.html and 1 more: loads from fonts.googleapis.com',
  ]);
});

test('auditOutsideLoads sees every way markup and styles can load a file', () => {
  for (const body of [
    '<link rel="preconnect" href="https://other.example">',
    "<link rel='icon' href='//other.example/a.svg'>",
    '<script defer src="https://other.example/a.js"></script>',
    '<img alt="" src="https://other.example/a.png">',
    '<img alt="" src="/a.png" srcset="/a.png 1x, https://other.example/b.png 2x">',
    '<video poster="https://other.example/a.jpg"></video>',
    '<iframe src="https://other.example/"></iframe>',
    "<style>@import 'https://other.example/a.css';</style>",
    '<style>@font-face { src: url(https://other.example/a.woff2) }</style>',
    '<div style="background:url(https://other.example/a.png)"></div>',
    '<script>const a = 1;</script ><img alt="a > b" src="https://other.example/a.png">',
    '<SCRIPT SRC="https://other.example/a.js"></SCRIPT>',
  ]) {
    assert.deepEqual(auditOutsideLoads(built(body)), ['index.html: loads from other.example'], body);
  }
  assert.deepEqual(auditOutsideLoads([{ rel: 'scan/styles.css', text: 'a { background: url("https://other.example/a.png") }' }]), [
    'scan/styles.css: loads from other.example',
  ]);
});

test('auditOutsideLoads lets through links, this site, data: and text that only looks like a tag', () => {
  for (const body of [
    '<a href="https://github.com/4DA-Systems/4DA">GitHub</a>',
    '<link rel="canonical" href="https://4da.ai/"><link rel="alternate" hreflang="de" href="https://4da.ai/streets/de/">',
    '<link rel="alternate" type="application/rss+xml" href="https://other.example/feed">',
    '<link rel="preload" href="/fonts/a.woff2" as="font"><img alt="" src="https://4da.ai/og-image.png">',
    "<link rel=\"icon\" href=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'%3E\">",
    "<script>el.innerHTML = '<img src=\"https://other.example/a.png\">';</script>",
    '<code>&lt;script src="https://other.example/a.js"&gt;</code>',
    '<!-- <img alt="" src="https://other.example/a.png"> -->',
  ]) {
    assert.deepEqual(auditOutsideLoads(built(body)), [], body);
  }
});
