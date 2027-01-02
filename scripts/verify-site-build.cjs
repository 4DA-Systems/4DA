#!/usr/bin/env node
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/*
 * verify-site-build.cjs — the pre-push "Verifying site build" step.
 *
 * WHY THIS EXISTS
 *   The hook used to run `(cd site && npx @11ty/eleventy --dryrun)`. In a fresh
 *   worktree (no site/node_modules) npx fetched whatever 3.x was newest from the
 *   registry instead of the locked version, and `--dryrun` always reports
 *   "Wrote 0 files" — so the step printed a success-shaped line that proved
 *   nothing, and could not tell a working build from one that produced no pages.
 *
 * WHAT IT DOES NOW
 *   - site deps installed            -> real build (locked Eleventy) into a temp dir,
 *                                       fail unless it wrote at least one file.
 *   - deps missing, site/ changed    -> `pnpm install --frozen-lockfile` in site/
 *                                       (~10 s), then the same real build.
 *   - deps missing, site/ unchanged  -> explicit "skipped: site deps not installed"
 *                                       line. Nothing this push touches can break it.
 *
 *   After a build that wrote pages it also reads the output and fails when a
 *   canonical link, an og:url or a sitemap <loc> names a URL the site does not
 *   answer 200 at. Cloudflare Pages serves X/index.html at /X/ and redirects /X
 *   there, and serves X.html at /X. On 2026-12-14 the download and MCP pages
 *   carried the redirecting form as their canonical, and the sitemap listed
 *   three redirecting URLs and none of the docs pages.
 *
 *   It also reads the built /.well-known/security.txt: a passed or unreadable
 *   Expires time fails the step (the file is void from that moment, RFC 9116),
 *   and the last 30 days before it print a warning.
 *
 *   It fails when a built page or stylesheet loads anything from another host.
 *   The privacy page says the only record of a visit is the host's server log,
 *   and until 2027-01-02 every page fetched its fonts from Google. It reads the
 *   markup and the styles, not what a script does: /merch asks Shopify for its
 *   products from a script, and this step does not see that.
 *
 * Usage: node scripts/verify-site-build.cjs [--site-changed]
 * Exit 0 = built (or explicitly skipped), 1 = build failed, wrote 0 files, a
 *          canonical / og:url / sitemap URL is not a served one, a page loads
 *          something from another host, or security.txt has expired.
 */
'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const SITE_DIR = path.resolve(__dirname, '..', 'site');

/** Pulls N out of Eleventy's summary line ("[11ty] Copied 22 Wrote 128 files in ..."). */
function parseWrittenCount(output) {
  const matches = [...String(output).matchAll(/Wrote (\d+) files?/g)];
  if (matches.length === 0) return null;
  return Number(matches[matches.length - 1][1]);
}

/** Decides what the step does: 'build', 'install-then-build' or 'skip'. */
function decide({ depsInstalled, siteChanged }) {
  if (depsInstalled) return 'build';
  return siteChanged ? 'install-then-build' : 'skip';
}

const ORIGIN = 'https://4da.ai';

/**
 * The path Cloudflare Pages answers 200 at for a built file (clean URLs):
 * index.html -> /, a/index.html -> /a/, a.html -> /a. `rel` uses forward slashes.
 */
function servedPath(rel) {
  if (rel === 'index.html') return '/';
  if (rel.endsWith('/index.html')) return `/${rel.slice(0, -'index.html'.length)}`;
  return `/${rel.slice(0, -'.html'.length)}`;
}

/** https://4da.ai and https://4da.ai/ are one URL. */
function normaliseUrl(url) {
  return url === ORIGIN ? `${ORIGIN}/` : url;
}

function tagAttribute(html, tagPattern, attribute) {
  const tag = html.match(tagPattern);
  if (!tag) return null;
  const value = tag[0].match(new RegExp(`${attribute}="([^"]*)"`));
  return value ? value[1] : null;
}

/**
 * Checks every built page's canonical and og:url, and every sitemap <loc>,
 * against the URLs the build is served at. Returns a list of problems.
 *
 * A page marked noindex may name another served page as its canonical (the
 * /download/<platform>/ redirect pages point at /download/). An indexable page
 * must name itself. The sitemap may list only served, indexable pages.
 *
 * pages: [{ rel: 'download/index.html', html: '...' }], sitemapXml: string | null
 */
function auditUrls(pages, sitemapXml) {
  const problems = [];
  const served = new Map();
  for (const page of pages) {
    const noindex = /<meta name="robots" content="[^"]*noindex/i.test(page.html);
    served.set(ORIGIN + servedPath(page.rel), { ...page, noindex });
  }
  for (const [url, page] of served) {
    const links = [
      ['canonical', tagAttribute(page.html, /<link\b[^>]*\brel="canonical"[^>]*>/i, 'href')],
      ['og:url', tagAttribute(page.html, /<meta\b[^>]*\bproperty="og:url"[^>]*>/i, 'content')],
    ];
    for (const [name, value] of links) {
      if (value === null) continue;
      const target = normaliseUrl(value);
      if (!served.has(target)) {
        problems.push(`${page.rel}: ${name} is ${value}, which this site does not serve (the page is served at ${url})`);
      } else if (target !== url && !page.noindex) {
        problems.push(`${page.rel}: ${name} is ${value}, another page (this one is served at ${url})`);
      }
    }
  }
  if (sitemapXml !== null) {
    for (const match of sitemapXml.matchAll(/<loc>([^<]*)<\/loc>/g)) {
      const page = served.get(normaliseUrl(match[1]));
      if (!page) {
        problems.push(`sitemap.xml: ${match[1]} is not a URL this site serves (it redirects or does not exist)`);
      } else if (page.noindex) {
        problems.push(`sitemap.xml: ${match[1]} is marked noindex`);
      }
    }
  }
  return problems;
}

// The <link> kinds that make the browser contact the host they name.
const LOADING_RELS = /\b(?:stylesheet|preconnect|dns-prefetch|preload|prefetch|modulepreload|prerender|icon|apple-touch-icon|manifest)\b/i;

/** The other host a URL names, or null for this site, a relative path and data:. */
function outsideHost(url) {
  const host = (url.trim().match(/^(?:https?:)?\/\/([^/?#\s]+)/i) || [])[1];
  return host && host.toLowerCase() !== new URL(ORIGIN).host ? host.toLowerCase() : null;
}

/** Every URL the text of a stylesheet loads: url(...) and @import "...". */
function styleUrls(css) {
  return [...css.matchAll(/url\(\s*["']?([^"')]+)|@import\s+["']([^"']+)/gi)].map((m) => m[1] || m[2]);
}

/** Every URL a page's own markup and styles load. Links a reader clicks are not loads. */
function loadedUrls(html) {
  const urls = [];
  for (const [, css] of html.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi)) urls.push(...styleUrls(css));
  // What is inside an inline script is text, not markup.
  const markup = html.replace(/(<script\b[^>]*>)[\s\S]*?<\/script>/gi, '$1').replace(/<!--[\s\S]*?-->/g, '');
  for (const [tag, name] of markup.matchAll(/<(link|script|img|image|iframe|video|audio|source|track|embed|object)\b[^>]*>/gi)) {
    if (name.toLowerCase() === 'link' && !LOADING_RELS.test((tag.match(/\brel=["']([^"']*)/i) || [])[1] || '')) continue;
    for (const [, attribute, value] of tag.matchAll(/\s(src|href|srcset|imagesrcset|poster|data)=["']([^"']*)/gi)) {
      if (/srcset$/i.test(attribute)) urls.push(...value.split(',').map((part) => part.trim().split(/\s+/)[0]));
      else urls.push(value);
    }
  }
  for (const [, style] of markup.matchAll(/\sstyle="([^"]*)"/gi)) urls.push(...styleUrls(style));
  return urls;
}

/**
 * Lists what the built files load from another host, one problem per host.
 * files: [{ rel: 'index.html' | 'scan/styles.css', text: '...' }]
 */
function auditOutsideLoads(files) {
  const byHost = new Map();
  for (const { rel, text } of files) {
    for (const url of rel.endsWith('.css') ? styleUrls(text) : loadedUrls(text)) {
      const host = outsideHost(url);
      if (!host) continue;
      if (!byHost.has(host)) byHost.set(host, new Set());
      byHost.get(host).add(rel);
    }
  }
  return [...byHost].map(([host, rels]) => {
    const [first] = rels;
    return `${first}${rels.size > 1 ? ` and ${rels.size - 1} more` : ''}: loads from ${host}`;
  });
}

/** Reads every built .css file under `outDir` as { rel, text }. */
function readBuiltStyles(outDir) {
  return fs
    .readdirSync(outDir, { recursive: true })
    .map(String)
    .filter((rel) => rel.endsWith('.css'))
    .map((rel) => ({ rel: rel.split(path.sep).join('/'), text: fs.readFileSync(path.join(outDir, rel), 'utf8') }));
}

/** Reads every built .html file under `outDir` as { rel, html }. */
function readBuiltPages(outDir) {
  const pages = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.html')) {
        pages.push({
          rel: path.relative(outDir, full).split(path.sep).join('/'),
          html: fs.readFileSync(full, 'utf8'),
        });
      }
    }
  };
  walk(outDir);
  return pages;
}

function auditBuiltSite(outDir) {
  const sitemap = path.join(outDir, 'sitemap.xml');
  return auditUrls(
    readBuiltPages(outDir),
    fs.existsSync(sitemap) ? fs.readFileSync(sitemap, 'utf8') : null,
  );
}

const SECURITY_TXT = path.join('.well-known', 'security.txt');

/**
 * security.txt (RFC 9116) is void once its Expires time has passed, and the RFC
 * asks for a time under a year ahead. A passed or unreadable date is a problem;
 * the last 30 days are a warning, so the date is moved before it lapses.
 */
function auditSecurityTxt(text, now = new Date()) {
  const problems = [];
  const warnings = [];
  if (!/^Contact:\s*\S+/m.test(text)) problems.push('security.txt has no Contact line');
  const expires = (text.match(/^Expires:\s*(\S+)\s*$/m) || [])[1];
  if (!expires || Number.isNaN(Date.parse(expires))) {
    problems.push('security.txt has no readable Expires line');
    return { problems, warnings };
  }
  const days = (Date.parse(expires) - now.getTime()) / 86_400_000;
  const where = 'site/src/.well-known/security.txt';
  if (days <= 0) problems.push(`security.txt expired on ${expires}: set a new Expires time in ${where}`);
  else if (days > 366) problems.push(`security.txt Expires (${expires}) is more than a year ahead: RFC 9116 asks for less`);
  else if (days <= 30) warnings.push(`security.txt expires in ${Math.ceil(days)} day(s), on ${expires}: set a new Expires time in ${where}`);
  return { problems, warnings };
}

/** Checks the built security.txt when the site has one in src/. */
function auditBuiltSecurityTxt(outDir, siteDir, now = new Date()) {
  if (!fs.existsSync(path.join(siteDir, 'src', SECURITY_TXT))) return { problems: [], warnings: [] };
  const built = path.join(outDir, SECURITY_TXT);
  if (!fs.existsSync(built)) {
    return { problems: ['security.txt is in site/src/.well-known/ but was not copied to the build (check the passthrough in site/eleventy.config.js)'], warnings: [] };
  }
  return auditSecurityTxt(fs.readFileSync(built, 'utf8'), now);
}

function eleventyBin(siteDir) {
  const name = process.platform === 'win32' ? 'eleventy.cmd' : 'eleventy';
  return path.join(siteDir, 'node_modules', '.bin', name);
}

function run(cmd, args, cwd) {
  return spawnSync(cmd, args, {
    cwd,
    encoding: 'utf8',
    windowsHide: true,
    // .cmd shims on Windows need a shell to launch.
    shell: process.platform === 'win32',
  });
}

function buildSite(siteDir) {
  const out = fs.mkdtempSync(path.join(os.tmpdir(), '4da-site-verify-'));
  try {
    const res = run(eleventyBin(siteDir), ['--quiet', `--output=${out}`], siteDir);
    const output = `${res.stdout || ''}${res.stderr || ''}`;
    if (res.status !== 0) {
      process.stdout.write(output);
      console.error('Site build failed. Fix site errors before pushing.');
      return 1;
    }
    const written = parseWrittenCount(output);
    if (!written) {
      process.stdout.write(output);
      console.error(
        `Site build wrote ${written === null ? 'an unknown number of' : '0'} files — ` +
          'expected the site pages. Check site/eleventy.config.js input/output dirs.',
      );
      return 1;
    }
    const problems = auditBuiltSite(out);
    if (problems.length > 0) {
      for (const problem of problems) console.error(`  ${problem}`);
      console.error(
        `Site build wrote ${written} files, but ${problems.length} canonical / og:url / sitemap ` +
          'URL(s) are not the form the site serves. Use /X/ for a page built to X/index.html ' +
          'and /X for a page built to X.html.',
      );
      return 1;
    }
    const outside = auditOutsideLoads([
      ...readBuiltPages(out).map(({ rel, html }) => ({ rel, text: html })),
      ...readBuiltStyles(out),
    ]);
    if (outside.length > 0) {
      for (const problem of outside) console.error(`  ${problem}`);
      console.error(
        `Site build wrote ${written} files, but ${outside.length} other host(s) would be told of each visit. ` +
          'The privacy page says the server log is the only record: serve the file from site/ instead.',
      );
      return 1;
    }
    const securityTxt = auditBuiltSecurityTxt(out, siteDir);
    for (const warning of securityTxt.warnings) console.warn(`  warning: ${warning}`);
    if (securityTxt.problems.length > 0) {
      for (const problem of securityTxt.problems) console.error(`  ${problem}`);
      console.error(`Site build wrote ${written} files, but security.txt needs attention.`);
      return 1;
    }
    console.log(`Site build OK: wrote ${written} files; canonical, og:url and sitemap URLs are all served forms, and no page loads from another host.`);
    return 0;
  } finally {
    fs.rmSync(out, { recursive: true, force: true });
  }
}

function main(argv) {
  if (!fs.existsSync(path.join(SITE_DIR, 'package.json'))) {
    console.log('Site build: skipped (no site/package.json).');
    return 0;
  }
  const action = decide({
    depsInstalled: fs.existsSync(eleventyBin(SITE_DIR)),
    siteChanged: argv.includes('--site-changed'),
  });
  if (action === 'skip') {
    console.log(
      'Site build: skipped: site deps not installed and this push does not touch site/ ' +
        '(run `pnpm --dir site install --frozen-lockfile` to verify it anyway).',
    );
    return 0;
  }
  if (action === 'install-then-build') {
    console.log('Site build: installing site deps (frozen lockfile)...');
    const res = run('pnpm', ['install', '--frozen-lockfile', '--silent'], SITE_DIR);
    if (res.status !== 0) {
      process.stdout.write(`${res.stdout || ''}${res.stderr || ''}`);
      console.error('Site deps failed to install, so the site build cannot be verified.');
      return 1;
    }
  }
  return buildSite(SITE_DIR);
}

if (require.main === module) {
  process.exit(main(process.argv.slice(2)));
}

module.exports = { parseWrittenCount, decide, servedPath, auditUrls, auditBuiltSite, auditSecurityTxt, auditOutsideLoads };
