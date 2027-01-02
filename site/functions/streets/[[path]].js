// The STREETS pages were deleted on 2027-01-02 (.ai/DECISIONS.md, AD-058).
//
// Removing the files is not enough on Cloudflare Pages: for up to a week after a
// page is removed, a data centre that served it keeps answering 200 with its
// stored copy. Measured on the day: /streets still opened in Sydney while the
// new deployment itself answered 404. A Function runs before that store, so
// every old address gives the site's own 404 page everywhere, at once.
//
// /api/streets/activate is a different path and is not touched by this file.
export async function onRequest({ request, env }) {
  const page = await env.ASSETS.fetch(new URL('/404', request.url));
  const headers = new Headers(page.headers);
  headers.set('Cache-Control', 'no-store');
  headers.delete('ETag');
  return new Response(request.method === 'HEAD' ? null : page.body, { status: 404, headers });
}
