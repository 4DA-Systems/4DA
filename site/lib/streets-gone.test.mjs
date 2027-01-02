import test from 'node:test';
import assert from 'node:assert/strict';
import { onRequest } from '../functions/streets/[[path]].js';

// Stands in for Pages' asset store, which answers 200 for /404 and, for up to a
// week, for a page that was removed.
const asked = [];
const env = {
  ASSETS: {
    async fetch(url) {
      asked.push(new URL(url).pathname);
      const html = new URL(url).pathname === '/404' ? 'the 404 page' : 'a stored STREETS lesson';
      return new Response(html, {
        status: 200,
        headers: {
          'Content-Type': 'text/html; charset=utf-8',
          'Cache-Control': 'public, s-maxage=604800',
          ETag: '"x"',
          'X-Content-Type-Options': 'nosniff',
        },
      });
    },
  },
};
const ask = (path, method = 'GET') =>
  onRequest({ env, request: new Request(`https://4da.ai${path}`, { method }) });

test('every old STREETS address gives the 404 page with a 404 status, never a stored lesson', async () => {
  for (const path of ['/streets', '/streets/', '/streets/sovereign-setup/', '/streets/de/stacking-streams/']) {
    const res = await ask(path);
    assert.equal(res.status, 404, path);
    assert.equal(await res.text(), 'the 404 page', path);
    assert.equal(res.headers.get('cache-control'), 'no-store', path);
    assert.equal(res.headers.get('etag'), null, path);
    assert.equal(res.headers.get('x-content-type-options'), 'nosniff', path);
  }
  assert.deepEqual([...new Set(asked)], ['/404']);
});

test('a HEAD request gets the status and no body', async () => {
  const res = await ask('/streets', 'HEAD');
  assert.equal(res.status, 404);
  assert.equal(await res.text(), '');
});
