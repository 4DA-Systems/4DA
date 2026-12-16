# 4DA Network Manifest

**This document lists every outbound network connection 4DA's own code makes, and the one local
port it listens on (§1f).** Run Wireshark while 4DA is running and every connection made by the
`fourda` process is accounted for below. On Windows you will also see connections from
`msedgewebview2.exe`: that is Microsoft's WebView2 browser runtime, which draws 4DA's window and
talks to Microsoft on its own (§5). Your
raw project files, source code, git history, file contents, and personal information **never leave
your machine** by default. Every flow that transmits anything *derived* from your local content —
chiefly the names of your dependencies, sent to the package registries for release checks (never
your code, never a private package name, and nothing at all with **Settings → Privacy → Registry
lookups** off, §2o) — is listed exhaustively in §4 ("What IS derived from local content and does
leave"). Advisory matching sends nothing about your dependencies: the OSV archive is downloaded and
matched on this machine (§2c). The one opt-in setting that sends text from your local files is
cloud embeddings (`allow_cloud_embeddings`, off by default, §2a).

4DA is local-first and privacy-first. There is **no telemetry, no analytics, and no crash
reporting** (see "Never" at the bottom). The only 4DA-operated server the app ever contacts is
`4da.ai`, for exactly two licence operations: a user-initiated recovery lookup (§2e) and, for paid
**subscription** keys only, a key-only renewal near expiry (§2k). Everything else is either a public third-party
content API, a cloud service you explicitly configured (BYOK LLM / translation / your own SMTP
server), or a one-time setup download.

---

## HTTP client identity

All shared outbound requests use a pooled `reqwest` client
(`src-tauri/src/http_client.rs`, and `src-tauri/src/sources/mod.rs::SHARED_CLIENT`) with:

- **User-Agent:** `Mozilla/5.0 (compatible; desktop-app)` — the default for source fetching,
  connectivity checks, license validation, and article scraping.
- **Exceptions (purpose-built User-Agents):**
  - crates.io adapter → `4DA-Developer-OS/1.0 (https://4da.ai)` (`sources/crates_io.rs`); the
    release-changelog lane sends the same to `static.crates.io` and `4DA-Developer-OS/1.0` to
    `registry.npmjs.org` (`release_changelog/fetch.rs`); the opt-in GitHub release-notes fallback
    sends `4DA-Developer-OS/1.0 (https://4da.ai)` to `crates.io`, `registry.npmjs.org` and
    `api.github.com` (`release_changelog/github.rs`, §2m)
  - HuggingFace / PapersWithCode / GitHub Advisory adapters → `4DA-Developer-OS/1.0`
    (`sources/huggingface.rs`, `sources/papers_with_code.rs`, `sources/cve.rs`)
  - OSV advisory archive download → `4DA/1.0 (local-osv-cache)` (`osv/cache.rs`)
  - Mastodon / Lemmy adapters → `4DA/1.0 (+https://4da.ai)` (`sources/mastodon.rs`,
    `sources/lemmy.rs`)
  - Feed checks you trigger in Settings / Toolkit → `Mozilla/5.0 (compatible; 4DA/1.0)`
    (`source_config_feeds.rs`) and `4DA/1.0 Feed Tester` (`toolkit_intelligence.rs`)
  - Team relay (only if you join/create a team) → `4DA-TeamSync/1.0` (`http_client.rs`)
- No cookies, no login, no tracking headers are sent on any request.
- **Certificates:** every outbound client starts from `http_client::outbound_builder` (a test,
  `every_production_client_starts_from_outbound_builder`, fails on a client built any other way),
  which trusts the operating system's certificate store (Windows certificate store, macOS
  Keychain, the Linux system bundle) in addition to the bundled Mozilla roots
  (`src-tauri/Cargo.toml`: reqwest `rustls-tls-native-roots` + `rustls-tls`). A corporate
  TLS-inspection root installed on the machine is therefore accepted.
- **Proxy:** the system proxy applies to every request: `HTTPS_PROXY` / `HTTP_PROXY` /
  `ALL_PROXY` with `NO_PROXY`, and on Windows the Internet Options proxy (reqwest's system-proxy
  support). `network.proxy_url` in `settings.json` is applied to every outbound client in its
  place (`http_client::proxy_for`). These bypass it: this machine and private networks
  (`localhost`, `*.local`, single-label host names, `127/8`, `10/8`, `172.16/12`, `192.168/16`,
  `169.254/16`, `100.64/10`, `::1`, `fc00::/7`, `fe80::/10`) and the hosts in `NO_PROXY`; a bare
  `NO_PROXY=*` does not switch off a proxy set in 4DA's settings (`http_client::bypasses_proxy`).
  Only an `http://` or `https://` proxy URL is used. Anything else (a `socks5://` URL, since SOCKS
  support is not compiled in, a typo such as `htpp://`, `ftp://`) makes requests fail rather than
  go out directly (`http_client::usable_proxy_url`). If the settings cannot be read when a client
  is built, that client refuses requests rather than going direct. The setting is read at
  start-up; change it, then restart 4DA.
- **Exception, app updates:** the update check (§2f) runs in the Tauri updater plugin, which builds
  its own HTTP client, so `network.proxy_url` and the OS trust store do not apply to it
  (`tauri-plugin-updater`).
  It sends no dependency name, only a fixed request for the update manifest.

---

## 1. Always-on

These run automatically while the app is open. Reading sources (Hacker News, Reddit, RSS and the
other "interests") are off on a new install and are turned on or off one by one in **Settings →
Sources**. The stack sources (npm, crates.io, PyPI, Go modules, OSV, GitHub Advisories) cannot be
turned off there (`src-tauri/src/source_enable_commands.rs`, `set_source_enabled`): the
dependency engine needs them. What they send about your dependencies is controlled instead by
**Settings → Privacy → Registry lookups** and the private-name rules (§2o).

### 1a. Connectivity pre-check (before a fetch into an empty cache)

Before the fetch an analysis makes when it finds the local cache empty, 4DA races a `HEAD` request
against five targets and treats the network as online as soon as any one succeeds
(`src-tauri/src/source_fetching/fetcher.rs`). Background refreshes (§1b) do not run it:

| Host | Request |
|---|---|
| `api.github.com` | `HEAD https://api.github.com` |
| `dns.google` (Google DNS) | `HEAD https://dns.google/resolve?name=example.com` |
| `hacker-news.firebaseio.com` | `HEAD https://hacker-news.firebaseio.com/v0/topstories.json` |
| `1.1.1.1` (Cloudflare) | `HEAD https://1.1.1.1/cdn-cgi/trace` |
| `httpbin.org` | `HEAD https://httpbin.org/get` |

- **Trigger:** an analysis that has no cached items to score (a first run), before it fetches; the
  answer is reused for 30 seconds.
- **Data sent:** `HEAD` only — no body, no user data.
- **If offline:** 4DA falls back to cached content and keeps working.
- **Disable:** no setting. It does not run while the cache holds items from the last 7 days.

### 1b. Content source fetches

All retrieve **public** developer content.

**When.** A background refresh reads every source that is on. While the app is open one runs at the
check interval of **Settings → Background Updates → Background Monitoring** (10 minutes unless you
change it; not while Background Monitoring is off), and one follows an analysis you start by hand.
The scheduled task (`fourda --engine-once`, only if you turned on background refresh) starts on its
own interval and reads the sources only if nothing has read them within the check interval, and
with every interest off at most once an hour (`src-tauri/src/headless_gates.rs`). A refresh skips a
source (`src-tauri/src/source_fetching/cadence.rs`):

- that it last read successfully less than its floor ago: **5 minutes** for every source except
  GitHub Advisories, **1 hour** for GitHub Advisories. GitHub allows an address 60 unauthenticated
  requests an hour, shared by every program on the machine, and one read is up to 3 requests for
  each ecosystem you use (33 at most), so one read an hour stays inside that budget however short
  the check interval is;
- whose server answered the last read with a rate limit and named a wait (`Retry-After`, or
  GitHub's reset time) that has not passed;
- that failed five times in a row: it is left alone for 10 minutes, then 1 hour, then 6 hours, or
  for the wait its server named if that is longer (`src-tauri/src/db/sources.rs`).

A refresh uses each source's deep read: the endpoints marked "(deep)" below as well as the others.
An analysis that finds the local cache empty (a first run) instead reads the plain endpoints of
every source that is on and was not read in the last 5 minutes, after the connectivity check of §1a
(`src-tauri/src/source_fetching/fetcher.rs`).

| Source | Host | Endpoint(s) | Trigger | Auth / data sent |
|---|---|---|---|---|
| Hacker News | `hacker-news.firebaseio.com` | `/v0/topstories.json`, `/v0/{new,best,ask,show}stories.json` (deep), `/v0/item/{id}.json` | auto | None |
| HN fallback | `hn.algolia.com`, `hnrss.org` | `hn.algolia.com/api/v1/search?tags=front_page`, `hnrss.org/frontpage` | only if HN primary fails | None |
| Reddit | `www.reddit.com` | `/r/{subreddit}/hot.json?limit={n}` | auto | None (public JSON) |
| Reddit fallback | `www.reddit.com` | `/r/programming/.rss` | only if Reddit primary fails | None |
| arXiv | `export.arxiv.org` | `/api/query?search_query={categories}&...` | auto | None |
| arXiv fallback | `arxiv.org` | `/rss/cs.AI` | only if arXiv primary fails | None |
| GitHub | `api.github.com` | `/search/repositories?q={query}&sort=stars`, `/repos/{owner}/{repo}/readme` | auto | Unauthenticated. Query holds language names + a date filter — no user data |
| GitHub fallback | `github.com` | `/trending?since=daily` | only if GitHub primary fails | None |
| RSS feeds | the curated catalog (below) plus any feed you add | `GET {feed_url}` | only while the RSS interest is on (off by default) | None |
| YouTube | `www.youtube.com` | `/feeds/videos.xml?channel_id={id}` (public Atom) | auto | None |
| Dev.to | `dev.to` | `/api/articles?per_page=30&top=7` (+ tag pulls on deep fetch) | auto | None |
| Lobsters | `lobste.rs` | `/hottest.json`, `/newest.json` (deep) | auto | None |
| Product Hunt | `www.producthunt.com` | `/feed` | auto | None |
| Bluesky | `public.api.bsky.app` | `/xrpc/app.bsky.feed.getFeed?feed=...whats-hot` | auto | None (public "What's Hot", no auth) |
| crates.io | `crates.io` | `/api/v1/crates/{crate}` | auto, unless Registry lookups is off (§2o) | Your **crate names**, one per request; private crates never (§2o). UA `4DA-Developer-OS/1.0` (`sources/crates_io.rs`) |
| npm | `registry.npmjs.org` | `/{package}/latest` | auto, unless Registry lookups is off (§2o) | Your **npm package names**, one per request; private packages never (§2o) (`sources/npm_registry.rs`) |
| PyPI | `pypi.org` | `/pypi/{package}/json` | auto, unless Registry lookups is off (§2o) | Your **Python package names**, one per request; private packages never (§2o) (`sources/pypi.rs`) |
| HuggingFace | `huggingface.co` | `/api/models` | auto | None |
| PapersWithCode | `huggingface.co` | `/api/daily_papers` (PwC API now redirects here) | auto | None |
| Stack Overflow | `api.stackexchange.com` | `/2.3/questions?...&site=stackoverflow&tagged={tag}&filter=withbody` | auto | None |
| Go modules | `proxy.golang.org` | `/{module}/@latest`, one request per module your `go.mod` files declare (200 ms apart). The global `index.golang.org` feed is never read | auto, only if Go modules were discovered, unless Registry lookups is off (§2o) | Your **full Go module paths**, except those matching `GOPRIVATE` / `GONOPROXY` / `GONOSUMDB`, replaced by a local directory, or declared by a `go.mod` on this machine, which are never sent (§2o) (`sources/go_modules.rs`) |
| GitHub Advisories | `api.github.com` | `/advisories?per_page=…&sort=published&direction=desc&published=>={date}[&ecosystem={eco}]` (paged via `Link`) | auto: a background refresh at most once an hour, and the app's hourly advisory scan (`monitoring_jobs.rs`, no ecosystem filter, 3 requests) | Unauthenticated. Ecosystem names + a date filter. UA `4DA-Developer-OS/1.0` (`sources/cve.rs`) |
| OSV advisories | none | none: the source reads the advisories the local mirror matched (§2c) | auto | **Nothing.** `sources/osv.rs` makes no request (a test, `the_desktop_osv_source_contacts_no_host`, fails if it does). The receipts-ledger mode `FOURDA_STRICT_MANIFEST=1`, which the desktop app never sets, still queries `api.osv.dev` per installed version (`sources/osv_live.rs`) |
| Mastodon | `hachyderm.io` | `GET /api/v1/timelines/tag/{tag}?limit={n}` (n ≤ 40); fallback `GET /tags/{tag}.rss` | auto | None. Public hashtag timelines for fixed dev tags (`rust`, `programming`, `javascript`, `python`, `golang`, `webdev`, `linux`, `devops`, `opensource`, `security`). UA `4DA/1.0 (+https://4da.ai)` (`sources/mastodon.rs`) |
| Lemmy | `programming.dev` | `GET /api/v3/post/list?type_=All&sort=Hot&limit={n}` (n ≤ 50); fallback `GET /feeds/all.xml?sort=Hot` | auto | None. UA `4DA/1.0 (+https://4da.ai)` (`sources/lemmy.rs`) |

**RSS feeds** (`sources/rss.rs`): with the RSS interest on, 4DA reads the curated catalog
`src-tauri/data/curated_feeds.json` (125 feeds on 116 hosts, loaded by
`source_fetching::load_default_rss_feeds`; any of them can be switched off in Settings) plus any
feed you add.

- **Interests** (Hacker News, Reddit, RSS and the other reading sources): Settings → Sources. One
  that is off makes **zero** network calls.
- **Stack sources** (npm, crates.io, PyPI, Go modules, OSV, GitHub Advisories) stay on; the
  registry ones send nothing while **Settings → Privacy → Registry lookups** is off, and never a
  private name (§2o).

### 1c. Article scraping

Many items arrive as a bare title or a short teaser. After each background fetch
(`content_enrichment.rs`, run at the end of every cache fill), 4DA fetches readable **text only**
(no images or media) for recent items that are still thin, so they are scored on what they say:

- **What is fetched:** the story link for HN, Lobsters, RSS and Lemmy items; the `[link]` target of
  a Reddit link post; the first outbound link in a Mastodon or Bluesky post (not mentions or
  hashtags); a dev.to post's full text from `dev.to/api/articles/{user}/{slug}`. Stack Overflow
  question bodies come with the list call above (`filter=withbody`), with no extra request.
- **Never fetched:** items that already carry their text (arXiv, CVE/OSV, registries, GitHub), and
  X/Twitter, Facebook, Instagram, LinkedIn, YouTube, Reddit and HN discussion pages.
- **Hosts:** any domain linked by the sources above, plus `dev.to`.
- **Data sent:** a plain `GET` with the default User-Agent. No cookies, no login. Internal and
  private network addresses are refused (SSRF guard).
- **Budget:** at most 60 fetches per cycle, 4 at a time, only for items from the last 48 hours; the
  same host is spaced 0.5 s apart (dev.to 1.1 s); 10 s timeout per page; a failed page is retried
  once, 6 hours later.
- **Scope:** only items from enabled sources are ever fetched, so disabling a source stops this too.

### 1d. Model-pricing refresh

On startup, 4DA refreshes its cost/context-window table for known LLM models
(`src-tauri/src/model_registry.rs::refresh_registry`, called from `app_setup.rs`):

- **Host:** `raw.githubusercontent.com`
- **Endpoint:** `GET .../BerriAI/litellm/main/model_prices_and_context_window.json`
- **Trigger:** once at startup, fire-and-forget, **at most once per 24 h** (cached otherwise).
- **Data sent:** plain `GET`, no user data, no parameters. Falls back to bundled/cached pricing on
  failure.
- **Disable:** offline operation skips it silently; the bundled table is used.

### 1e. Release changelogs (registry package archives)

When a release of one of your dependencies is graded as news for a project that pins it (a
breaking upgrade, a new minor, or a yanked pin), 4DA reads the changelog that ships **inside the
package itself** to say what changed between your version and the new one
(`src-tauri/src/release_changelog/`):

| Host | Request | Data sent |
|---|---|---|
| `static.crates.io` | `GET /crates/{crate}/{crate}-{version}.crate` | The crate name and the **new, public** version. User-Agent `4DA-Developer-OS/1.0 (https://4da.ai)` |
| `registry.npmjs.org` | `GET /{package}/{version}` (version manifest, for `dist.tarball`), then that tarball | The package name and the **new, public** version |

- **Same party, nothing new disclosed:** `static.crates.io` is crates.io's own download host,
  and both registries already receive these package names from the release watch (§1b). The
  version sent is the one the registry itself announced. **Your installed version is never sent**;
  the range is cut on your machine.
- **Never contacted for this by default:** GitHub, docs sites, or any host a registry document
  points to. The archive URL must be https on one of the two hosts above, and a redirect off them
  is not followed. If the package ships no changelog, the card says so; nothing else is fetched,
  **unless you turn on "Release notes from GitHub" (Settings → Privacy, off by default)**, which
  reads the project's GitHub releases for that one release instead (§2m).
- **Read, never run:** archive contents are read in memory as text. Nothing is written to disk
  or executed; only a root-level changelog file is kept. Archives over 5 MB compressed or 64 MB
  uncompressed are refused; a single file over 2 MB is skipped.
- **Budget:** each archive is fetched **once** and cached in the local database. In the
  background (after a fetch cycle) at most 6 archives per cycle, 1.1 s apart; opening a release
  card reads its archive on demand if the background pass has not. 30 s timeout per archive.
- **Disable:** turn off **Settings → Privacy → Registry lookups** (§2o): no archive is fetched and
  the card says the release was not looked up (`release_changelog/mod.rs` `changelog_for`). A
  private package's archive is never fetched.

### 1f. Local listener: Signal Terminal on `127.0.0.1:4446` (inbound, this machine only)

Not an outbound connection; listed so that nothing 4DA listens on is undocumented. Every time the
app starts it serves a small web page and read-only JSON API, the **Signal Terminal**, for a browser
tab or your own scripts on this machine: signals, the briefing, radar, decisions, knowledge gaps,
search over already-scored items, and a live event stream (`src-tauri/src/signal_terminal.rs`
`start_signal_terminal`, called from `app_setup.rs` during startup).

- **Address:** bound to `127.0.0.1` only, port **4446** (4447 in development builds). Other machines
  on your network cannot reach it.
- **Host check:** every request, including the page itself, must carry a `Host` header of
  `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>`; anything else gets `403`. This stops a
  web page from reaching it through DNS rebinding. No cross-origin (CORS) headers are sent.
- **Token:** every `/api/*` route requires an `X-4DA-Token` header equal to a 32-character random
  token that 4DA generates on first start and keeps in `signal_terminal_token.txt` in its data
  directory (Windows `%APPDATA%\com.4da.app\data`). The token survives restarts; delete the file and
  a new one is generated at the next start. A missing or wrong token is `401` (compared in constant
  time), with no exception for local callers. `/api/stream` also accepts `?token=` because a
  browser `EventSource` cannot set headers. The routes without a token serve fixed UI pages only.
- **What it exposes:** the same intelligence the app shows you. `/api/decisions` and `/api/gaps`
  include local project paths. Any program running under your user account can read the token
  file and therefore the API — the same account can already read 4DA's database directly.
- **Nothing outbound:** the routes read 4DA's in-memory state and local database; none of them
  makes a network request.
- **Disable:** there is no setting to turn it off yet. It stops when 4DA quits. If the port is
  already taken (for example by a second 4DA instance) it simply does not start.

---

## 2. Conditional / opt-in

None of these run unless you take an action (configure a key, join a team, or have local
dependencies discovered). §2o is the switch and the private-name rules for every flow that sends a
dependency name.

### 2a. BYOK cloud LLM (relevance judging)

Only contacted when you configure an LLM API key. Default is **local** (Ollama / in-process
embeddings) — with no key configured, zero LLM network calls leave the machine.
(`src-tauri/src/llm.rs`, `src-tauri/src/llm_judge.rs`)

| Provider | Host | Endpoint |
|---|---|---|
| Anthropic | `api.anthropic.com` | `POST /v1/messages` |
| OpenAI | `api.openai.com` | `POST /v1/chat/completions`, `POST /v1/embeddings` |
| OpenAI-compatible (your `base_url`) | e.g. `api.groq.com`, `api.mistral.ai`, plus front-end-offered Google Gemini (`generativelanguage.googleapis.com/v1beta/openai`) / OpenRouter / Together / DeepSeek | `POST {base_url}/chat/completions` |
| Ollama (local) | `localhost:11434` (configurable) | `POST /api/chat`, `/api/embed`, `/api/embeddings`, `GET /api/version`, `/api/tags`, `POST /api/pull` |

- **What is sent:** the system prompt (scoring rubric) plus item **titles and content snippets**.
  Content per item is **capped at 2000 characters** (`llm_judge.rs`). **No raw project code, file
  contents, or git history is ever sent.**
- **Privacy control:** Settings → Privacy → `llm_content_level`. Set to `titles_only` to send
  titles with **no** snippet body; default `full` sends the 2000-char-capped snippet. The setting
  covers every prompt that carries item text: the ingest and rerank judges, the verdict re-judge
  drain, search synthesis, briefings and channels (`src-tauri/src/llm_egress.rs`; a pre-commit gate
  fails any new model call that bypasses it). A model on this machine (Ollama, or a `base_url` on
  localhost) is exempt, because nothing leaves the machine.
- **Auth:** your key, sent as `x-api-key` (Anthropic) or `Authorization: Bearer` (OpenAI-compatible).
  Keys are stored in your OS credential store (Windows Credential Manager / macOS Keychain / Linux
  Secret Service) and removed from `settings.json` once the credential store has verified them. If
  the credential store is unavailable they stay in `settings.json`, restricted to your user account
  (owner-only permissions), and Settings shows which storage is in use. Either way they are never
  sent anywhere but the provider you chose.
- **Key check / model list:** when you test a key or open the model picker, 4DA calls that same
  provider: `POST api.anthropic.com/v1/messages` (a 1-token "hi"), `GET api.openai.com/v1/models`,
  `POST {base_url}/chat/completions` (a 1-token "hi") or `GET {base_url}/models`
  (`src-tauri/src/settings/validation.rs`, `settings_commands_llm/mod.rs`). Local-server detection
  probes only this machine: `localhost:11434/api/version`, `localhost:1234/v1/models`,
  `localhost:8080/v1/models`, `localhost:1337/v1/models`.
- **Embeddings:** `POST api.openai.com/v1/embeddings` is used **only** if you turn on
  `allow_cloud_embeddings` (off by default; `src-tauri/src/embeddings.rs`). Setting an LLM key
  alone never routes embeddings to the cloud. With it on, the text being embedded goes to OpenAI —
  that includes **chunks of text from your local files** (README and other indexed context chunks,
  `ace/readme_indexing.rs`, `reembed_space.rs`), not just item titles. See §4.
- **Retention (zero-retention defaults):** first-party **OpenAI** requests send `store: false`,
  opting out of OpenAI storing the completion for their dashboard/retrieval. **Anthropic** has no
  per-request retention control — zero-data-retention is an account-level agreement you make with
  Anthropic. **OpenAI-compatible** providers (Groq, Mistral, OpenRouter, …) are governed by each
  provider's own data policy; `store` is OpenAI-specific and is deliberately *not* sent to them
  (they may reject unknown fields, and it would have no effect). **Google Gemini** on its free (unpaid) tier may
  use what you send to improve Google's products, with human review; a billed Gemini API key does
  not (Gemini API Additional Terms, "Unpaid Services"). Settings shows this while Gemini is selected. In every case your data goes only to
  the provider you chose — never to 4DA.
- **Fallback:** on a cloud failure (network, not rate-limit) 4DA falls back to local Ollama.
- **Disable:** remove the API key / select Ollama as the provider.

### 2b. Cloud translation (consent-gated)

Off by default. Only used if you enable a cloud translation provider and supply its key
(`src-tauri/src/translation_providers.rs`).

| Provider | Host | Endpoint |
|---|---|---|
| DeepL | `api-free.deepl.com` / `api.deepl.com` | `POST /v2/translate` |
| Microsoft Translator | `api.cognitive.microsofttranslator.com` | `POST /translate` |
| Google Translate | `translation.googleapis.com` | `POST /language/translate/v2` |

- **What is sent:** the text you asked to translate, plus your key.
- **Disable:** leave cloud translation off (the default); local translation paths send nothing.

### 2c. Dependency advisories (OSV) and registry release checks

Advisory matching **sends nothing about your dependencies.** For each ecosystem your projects use,
4DA asks whether OSV published a newer advisory archive (an HTTP `HEAD` with the stored ETag),
downloads it when it did, and matches it against your installed versions on this machine
(`src-tauri/src/osv/sync.rs`, `osv/sync_pass.rs`, `osv/cache.rs`). The request is the same for
every install. Until 2026-11-12 each pass also POSTed every dependency name to
`api.osv.dev/v1/querybatch`, which stored nothing (audit P2); a test,
`a_pass_requests_only_the_public_archive`, now fails if a pass requests anything but the archive.
The registry release check below does send package names, and stops with Registry lookups (§2o).

| Host | Endpoint | Data sent |
|---|---|---|
| `osv-vulnerabilities.storage.googleapis.com` | `HEAD` / `GET /{ecosystem}/all.zip` | Nothing from your machine: plain requests for the public archive (User-Agent `4DA/1.0 (local-osv-cache)`) |
| `registry.npmjs.org` | `GET /{package}` (abbreviated packument, `Accept: application/vnd.npm.install-v1+json`) | The package name only |
| `crates.io` | `GET /api/v1/crates/{crate}` | The crate name only. User-Agent `4DA-Developer-OS/1.0 (https://4da.ai)` |
| `pypi.org` | `GET /pypi/{package}/json` | The package name only |

- **Registry release check** (the last three rows, `src-tauri/src/osv/release_facts.rs`): after each
  sync, for packages that have a **version-confirmed advisory** only, 4DA reads which releases exist
  and which the registry withdrew (crates.io and PyPI *yanked*, npm *deprecated*), so a fix target
  never names one. At most 300 packages per sync (packages with no answer yet first, then the
  oldest), at most 4 npm/PyPI requests at a time, none started after 150 s; each re-read at most
  once a day; the answer is
  kept in the local database. **Your installed version is never sent.** Nothing is read while
  **Settings → Privacy → Registry lookups** is off, and a private package name is never read
  (`release_facts.rs` `wanted`, `registry_privacy::may_look_up`, §2o). Requests to crates.io are
  spaced 1.1 s apart. Go modules are not checked (their `retract` directives are not read).
  Offline or with lookups off, targets come from the advisory data alone, as before.
- **Parent releases (npm, `src-tauri/src/osv/parent_release_load.rs`):** when a vulnerable npm
  copy is transitive and the installed package that pulls it in pins it below its fix, the same
  abbreviated document (`GET /{package}`, name only) is also read for that **parent** — and for the
  declared dependency the parent arrives through — so the plan can name the parent release whose
  own requirement admits a fixed copy. These are packages already installed in your projects; only
  their names are sent, never a version, and never a private one. Same 300-per-sync cap, daily
  re-read, local cache and Registry lookups switch as above; the per-release requirements kept are
  only those on the vulnerable package.
- **Parent release lists (crates.io, PyPI, `osv/parent_hint.rs` `wanted_release_lists`):** for
  the same kind of parent in a Cargo or Python project (and the declared dependency it arrives
  through), the same release-list document (`GET /api/v1/crates/{crate}` /
  `GET /pypi/{package}/json`, name only) is read, so the plan can say when the installed parent is
  already its newest release and no release fixes the copy yet ("blocked upstream"). No new
  destination and no new data: the same registries, package names only, the same cap, cache,
  daily re-read, switch and private-name rule.
- **Held dependencies (npm, audit 6.2.5 D-4, `src-tauri/src/osv/release_facts_held.rs`,
  `osv/held_targets.rs`):** a fix target is also judged by what it installs at a fixed version. The
  vulnerable package's own abbreviated document (already read above, no new request) is kept per
  release for the dependencies it exact-pins or narrowly ranges (`~1.2.3`, `^0.x`, `1.2.x`, a `<`
  bound, a hyphen range), from the lowest installed copy up. **New requests:** for each
  dependency held through a narrow range, its abbreviated document (`GET /{package}` on
  `registry.npmjs.org`, name only) is read in a second round of the same release check, under the
  same 300-per-sync cap, 4-at-a-time limit, 150 s budget, daily re-read and switch. The held names
  are also matched in the downloaded npm archive, so their advisories are known locally; nothing
  about them is sent to OSV (`osv/sync.rs` `with_held_names`). Offline or with lookups off,
  targets are judged from the facts already stored, which are used for up to 30 days; an npm
  package with no stored facts (or facts that do not reach back to its target) says what it holds
  was NOT CHECKED.
- **Trigger:** background, at startup, **only if dependencies exist** and the local mirror was last
  synced **> 6 hours ago** (`app_setup.rs`).
- **Size:** an archive is downloaded whole, never in parts, and only for the ecosystems your
  projects use. On 2026-12-15 the archives were: npm 224 MB, PyPI 39 MB, Go 13 MB, Packagist 12 MB,
  RubyGems 5 MB, crates.io 4 MB. A download happens only when a check finds that OSV published a
  new archive, and OSV republishes through the day (the npm archive at 01:33 and again at 06:48 UTC
  that day), so a machine that stays on can download the npm archive at each six-hourly check: up
  to four times a day, about 0.9 GB. On a metered connection, set the environment variable
  `FOURDA_OSV_MAX_AGE_HOURS` to a whole number of hours above 6 (`24` checks once a day,
  `osv/sync.rs`); 4DA then also treats its advisory data, and an upgrade plan built from it, as
  current for that long. The app has no setting for this.
- **Disable:** the registry rows stop with **Settings → Privacy → Registry lookups** (§2o). The
  archive download is not tied to your data and keeps running; without it advisories go stale and
  4DA says so.

### 2d. License validation (Keygen)

Only contacted for an older Keygen-format license key (`src-tauri/src/settings/license/keygen.rs`).
The `4DA-…` keys sold today (issued by `site/functions/api/license/activate.js`) are verified
offline against the embedded signing key and are **never** sent to Keygen (`keygen.rs`, the
`starts_with("4DA-")` guard in `validate_license_key_keygen_inner`). A monthly or annual `4DA-` key
contacts `4da.ai` only near expiry, to renew (§2k); a lifetime key contacts nothing.

- **Host:** `api.keygen.sh`
- **Endpoint:** `POST /v1/accounts/runyourempirehq/licenses/actions/validate-key`
- **Data sent:** `{"meta":{"key": <license key>}}` — the **license key only**. No device fingerprint,
  no machine identifiers, no usage data, no telemetry.
- **Offline:** if unreachable, the current tier is preserved (never downgraded). Successful
  validations cache locally for 24 h.
- **Offline signature check:** signed keys are *also* verified locally against an embedded
  ed25519/minisign key — purely cryptographic, no server contact.
- **Disable:** don't enter a license key (free tier makes no call).

### 2e. License recovery (user-initiated)

(`src-tauri/src/settings_commands_license.rs`)

- **Host:** `4da.ai` — the only 4DA-operated server the app ever contacts (see also §2k).
- **Endpoint:** `GET https://4da.ai/api/license/activate?email={email}`
  (builds before 2026-08-20 call the same endpoint at its old `/api/streets/activate` path)
- **Trigger:** only when you click "Recover License by Email" in Settings.
- **Data sent:** your purchase email (query parameter).
- **Data returned:** **not the key.** The server emails the key to the address on file and
  replies with the same acknowledgement whether or not that address holds a licence. The app
  cannot prove you own the address you typed, so the key goes to the mailbox instead — that
  also means the endpoint can't be used to look up whether someone else is a subscriber.

### 2f. App updates (Tauri updater)

(`src-tauri/tauri.conf.json` → `plugins.updater`)

- **Host:** `github.com` (GitHub Releases)
- **Endpoint:** `GET /4DA-Systems/4DA/releases/download/desktop-latest/latest.json`
  (GitHub serves release downloads by redirecting to its asset CDN on a `*.githubusercontent.com`
  host; an accepted update's installer is fetched the same way)
- **Trigger:** shortly after startup, once per session; silent on failure.
- **Data sent:** plain `GET` — no version reporting, no device info. Updates are
  **minisign-verified** against the embedded public key before install; the user must click to apply.
- **Proxy:** the updater plugin builds its own client, so `network.proxy_url` and the OS trust
  store do not apply to it (see "HTTP client identity"). It sends no dependency name.

### 2g. Team relay (only if you create/join a team)

(`src-tauri/src/team_sync_scheduler.rs`) — there is **no hardcoded relay host**. The relay is a
**user-configured `relay_url`**; encrypted metadata (XChaCha20-Poly1305) is synced to it only if you
set up a team. With no team configured, zero calls are made. Disable by not joining a team.

**Not in release builds:** team sync is compiled only with the `team-sync` Cargo feature, and
outbound webhooks (`webhooks/`, `POST` to a URL you register, signed `X-4DA-Signature-256`) and SSO
(`sso_crypto.rs`, `GET {issuer}/.well-known/openid-configuration` + its `jwks_uri` on the identity
provider you configure) only with the `enterprise` feature. Neither feature is in the default build
(`src-tauri/Cargo.toml`: `default = ["fastembed-local"]`), so shipped builds contain no code for them.

### 2h. Developer Toolkit HTTP probe (manual only)

A user-triggered tool to test API endpoints. **Never automatic.** Restricted to an allowlist
(`src-tauri/src/toolkit_http.rs`): `api.openai.com`, `api.anthropic.com`,
`generativelanguage.googleapis.com`, `api.keygen.sh`,
`hacker-news.firebaseio.com`, `www.reddit.com`, `oauth.reddit.com`, `api.github.com`, `api.x.com`,
`export.arxiv.org`, `www.youtube.com`, `lobste.rs`, `dev.to`, `www.producthunt.com`, plus
`localhost`/`127.0.0.1`/`0.0.0.0` **on the Ollama port 11434 only** (no other local service is
reachable). The host is taken from a real URL parser and must match exactly; URLs carrying a
username/password are rejected, and every redirect hop is re-checked against the same allowlist.
Anything off the allowlist is rejected.

**Feed checks (manual only).** When you add or test a feed, 4DA fetches the URL you typed — a plain
`GET`, internal/private addresses refused — to confirm it is a valid RSS/Atom feed or to discover the
feed link on that page (`source_config_feeds.rs::validate_rss_feed`, `toolkit_intelligence.rs::toolkit_test_feed`).
Adding a YouTube channel fetches `www.youtube.com/feeds/videos.xml?channel_id={id}` once to check it.

### 2i. Twitter / X (BYOK)

(`src-tauri/src/sources/twitter.rs`) — completely silent unless you provide an X API Bearer Token.

- **Host:** `api.x.com`
- **Endpoints:** `/2/users/by/username/{handle}`, `/2/users/{id}/tweets`,
  `/2/tweets/search/recent` (deep fetch).
- **Auth:** your Bearer Token, sent only to `api.x.com`. No key = zero calls.

### 2j. MCP server `dependency_check` (only when an agent calls the tool)

The `@4da/mcp-server` tool `dependency_check` (`src/live/npm-packument.ts` in [4DA-Systems/4da-mcp-server](https://github.com/4DA-Systems/4da-mcp-server),
`crates-versions.ts`) judges a version an agent is about to install. It runs only when an agent
calls it, and sends nothing while `FOURDA_OFFLINE=true`.

| Host | Endpoint | Data sent |
|---|---|---|
| `registry.npmjs.org` | `GET /{package}` (full packument, `Accept: application/json`) | **Package name only.** Cached on disk with its ETag; repeat reads send `If-None-Match` (the registry's own ETag) |
| `crates.io` | `GET /api/v1/crates/{crate}/versions?per_page=100&sort=semver` (paged), `GET /api/v1/crates/{crate}` | **Crate name only.** User-Agent `4DA-MCP-Server/1.0 (https://4da.ai)`; at most one request per second |
| `index.crates.io` | `GET /{prefix}/{crate}` (sparse index) | **Crate name only** |
| `api.osv.dev` | `POST /v1/querybatch`, `GET /v1/vulns/{id}` | Package names **and versions** (the installed and the proposed one), as `vulnerability_scan` already sends |

### 2k. License renewal (Signal subscriptions only)

(`src-tauri/src/settings/license/renewal.rs`, server `site/functions/api/license/renew.js`)

A subscription key carries its own expiry (monthly ~35 days, annual ~1 year). So that a paying
subscriber is never dropped to Free between billing periods, the app renews the key itself.

- **Host:** `4da.ai`
- **Endpoint:** `POST https://4da.ai/api/license/renew`
- **Data sent:** `{"key": <your current licence key>}` — **the key only** (it already embeds the
  purchase email). No device fingerprint, machine identifiers, usage data or telemetry.
- **When:** only if you hold a monthly/annual Signal key **and** it expires within 10 days (or
  expired less than 60 days ago). First check ~2 minutes after launch, then at most every 12 hours —
  in practice about once per billing period. Also once when you paste an **expired** subscription key
  into Settings → License, to exchange it for the current one. **Free users, lifetime keys and Keygen
  keys never call.**
- **Data returned:** a renewed key valid to the end of the period you have paid for (checked live
  against Stripe; at most 7 days ahead while a failed card is being retried), or "current" /
  "not entitled". Nothing is stored on our side beyond the key already kept against your Stripe
  customer record, plus a one-time marker that your app renews by itself — which stops the monthly
  email carrying a replacement key.
- **Offline / refused:** the current key is kept and simply runs to its own expiry — the call can
  never downgrade you.
- **Disable:** remove the licence key (Settings → License). A cancelled subscription stops renewing
  on its own.

The installed version and the proposed version are never sent to a registry: both are picked out
of the full release list on your machine. Only OSV receives versions.

### 2l. Digest email over SMTP (opt-in)

(`src-tauri/src/digest_email.rs`, `monitoring_jobs.rs`) — silent unless you configure **both** a
digest email address and an SMTP server in the digest settings. Mail goes straight from your
machine to the SMTP server you named; 4DA operates no mail server and never sees it.

- **Host / port:** whatever you entered (`digest.smtp.host`, `digest.smtp.port`). No default host.
- **Data sent:** your SMTP username and password (SMTP AUTH), the from/to addresses, and the
  digest itself — period, item counts, source and topic breakdown, and the top items' titles,
  links, relevance scores, the topics of yours they matched, and any summary / signal note. "Send test email" sends a fixed one-line message instead of the digest.
- **Encryption:** with `use_tls = true` the connection is upgraded with STARTTLS before
  authenticating. **With `use_tls = false`, your SMTP credentials and the digest are sent
  unencrypted** over the network — only use that for a mail relay on your own machine or LAN.
- **Trigger:** on the digest schedule (daily/weekly) while the app runs, plus the manual test.
- **Disable:** clear the digest email address or the SMTP settings.

### 2m. Release notes from GitHub (opt-in, off by default)

(`src-tauri/src/release_changelog/github.rs`) — silent unless you turn on **Settings → Privacy →
Release notes from GitHub** (`privacy.github_release_notes`, default `false`). With it on, when the
release lane (§1e) finds nothing for a graded release (the package ships no changelog, the
changelog cannot be read, or it has no entry for the release), 4DA reads the project's own GitHub
release notes for that release instead:

| Host | Request | When | Data sent |
|---|---|---|---|
| `crates.io` / `registry.npmjs.org` | `GET /api/v1/crates/{crate}` / `GET /{package}/{version}` | only if the setting is on and the package archive yields nothing for the release | The package name and the new public version — the same registries and names as §1b/§1e; read for the `repository` URL in the registry's own metadata |
| `api.github.com` | `GET /repos/{owner}/{repo}/releases?per_page=100&page={n}` (at most 3 pages) | only if the setting is on, the archive yields nothing, and the registry entry links a `github.com` repository | **The GitHub repository of that dependency**, so GitHub learns which repositories you depend on. Unauthenticated (no token, no account), User-Agent `4DA-Developer-OS/1.0 (https://4da.ai)` |

- **New party:** this is the only flow that tells GitHub which of your dependencies' repositories
  you read. That is why it is off by default. Your installed version is not sent; pages are read
  newest first and stop at the first release at or below it, so the number of pages requested
  depends on how far behind you are.
- **Only github.com, only the registry's link:** the repository comes from the package's registry
  metadata, never guessed from its name; a repository on any other host is skipped, and a
  redirect off the three hosts above is not followed. A release counts only when its tag names an
  exact version of the package (`1.2.3`, `v1.2.3`, monorepo `pkg@1.2.3` / `pkg-v1.2.3`).
- **Rate limits:** GitHub allows 60 unauthenticated requests an hour. A rate-limited answer is
  shown on the card ("try again after HH:MM UTC"), is never cached, and 4DA sends nothing more to
  GitHub until the limit resets.
- **Read, never run:** release notes are third-party text, parsed as data by the same parser as a
  package changelog (control and bidirectional characters stripped, entries capped) and shown on
  the card with "From the project's GitHub releases". Answers are cached locally (found notes 120
  days, "no release found" 24 h) under a parser version, so each release is read once.
- **Disable:** turn the setting off. Nothing is sent to GitHub for release notes while it is off.

### 2n. Agent hand-off (only when you click)

(`src-tauri/src/agent_handoff.rs`, `src/lib/agent-handoff.ts`) — **4DA makes no network call here.**
"Fix with Claude Code" on a Preemption card and "Ask Claude Code" on the Brief hand a prompt to a
coding agent installed on this machine, through the link handler that agent registered with the
operating system:

| Agent | What 4DA opens (locally) |
|---|---|
| Claude Code (terminal) | `claude-cli://open?cwd=<project folder>&q=<prompt>` |
| Claude Code in VS Code | `vscode://anthropic.claude-code/open?prompt=<prompt>` |
| Cursor | `cursor://anysphere.cursor-deeplink/prompt?text=<prompt>` |

- **Nothing is sent until you press Enter.** Each link only fills in the agent's input box. When
  you send it, that agent sends it to its own provider **under your own account and plan** — 4DA
  never sees, stores or handles your agent's credentials, and never runs an agent itself.
- **What the prompt contains:** dependency names, the installed and fix versions, advisory IDs
  (GHSA/CVE/RUSTSEC/PYSEC/GO) and a short project label (`code/shop`). It is built only from
  those structured fields; advisory summaries and other third-party text are never copied in. The
  project's folder path is used only to open Claude Code in that folder.
- **Windows without Windows Terminal:** Claude Code's link handler cannot open a window there, so
  4DA copies the prompt to your clipboard and opens an empty Claude Code in a new console in the
  project folder for you to paste into. **Copy prompt** puts the same prompt on your clipboard for
  any other agent (Codex, Gemini CLI, Copilot).
- **Disable:** don't click it. Nothing happens without a click, and detection only reads which
  link handlers are registered (Windows registry, macOS app bundles, Linux `mimeapps.list`).

### 2o. Registry lookups switch and private package names

(`src-tauri/src/registry_privacy.rs`, `registry_privacy_parsers.rs`) Every request that sends a
dependency name to a public registry asks `registry_privacy` first: the npm, crates.io, PyPI and Go
module sources (§1b), the registry release check (§2c), the release-changelog lane (§1e) and its
GitHub fallback (§2m). A test, `every_registry_lookup_asks_registry_privacy`, fails on a file that
builds a registry URL without asking.

- **Settings → Privacy → Registry lookups** (`privacy.registry_lookups`, on by default). Off, none
  of those requests is made, from the next request on. Advisory matching is unaffected (§2c: it
  sends nothing). What was not looked up is shown as not checked: Preemption says "Release checks
  are off", fix versions come from the advisory data alone, and a release card says the release
  was not looked up (`osv/readiness.rs` `registry_lookups_off`).
- **Private names are never sent**, with the switch on or off:

  | Ecosystem | Never sent |
  |---|---|
  | Go | modules matching `GOPRIVATE`, `GONOPROXY` or `GONOSUMDB` (from the environment, else the `go env -w` file), with Go's own prefix-pattern rules; every module when `GOPROXY` does not include `proxy.golang.org` (a corporate proxy, `direct`, `off`); modules a `go.mod` `replace`s with a local directory; the module a scanned `go.mod` declares |
  | npm | packages in a scope that an `.npmrc`, a Yarn 2+ `.yarnrc.yml` (`npmScopes`) or a Yarn 1 `.yarnrc` (`"@scope:registry"`) routes to a non-public registry (the project's files, its parent folders', and the ones in your home folder); every npm package of a project whose `.npmrc` `registry=`, `.yarnrc.yml` `npmRegistryServer` or `.yarnrc` `registry` is not the public one; every npm package when your home folder's files, `npm_config_registry`, `YARN_NPM_REGISTRY_SERVER` or `YARN_REGISTRY` do |
  | Cargo | crates whose `Cargo.lock` source is not crates.io (git, another registry, no source: workspace members and path crates); crates a `Cargo.toml` takes from `path`, `git` or `registry`; the project's own `[package]` |
  | PyPI | packages a `uv.lock` / `poetry.lock` takes from anywhere but pypi.org; packages a requirements file or a PEP 621 dependency list takes from a URL (`name @ git+…`); Poetry dependencies with `git`, `path`, `url` or `source`; `[tool.uv.sources]` entries with `git`, `path`, `url`, `index` or `workspace`; `Pipfile` packages with `git`, `path`, `file` or `index`; the project's own name (`pyproject.toml`); every PyPI package of a project whose requirements (`-i`, `--index-url`, `--extra-index-url`, `--find-links`), `pyproject.toml` (`[[tool.uv.index]]`, `[[tool.poetry.source]]`) or `Pipfile` (`[[source]]`) name another index; every PyPI package when `PIP_INDEX_URL`, `PIP_EXTRA_INDEX_URL`, `UV_INDEX_URL`, `UV_DEFAULT_INDEX`, `UV_INDEX`, `UV_EXTRA_INDEX_URL` or your pip / uv configuration file does |

  Project files are read from each project folder in the dependency inventory. The set is
  recomputed when the inventory changes (checked every 30 seconds) and at least every 10 minutes.
  If the inventory cannot be read, every registry name is withheld until it can be. Preemption counts the dependencies withheld this way ("N private
  packages are never looked up"; `private_not_looked_up`), because their releases are not checked.

---

## 3. Setup-time (one-time downloads)

Embeddings run **in-process via fastembed (ONNX Runtime) with zero network** once the model is on
disk. The ONNX runtime ships in the installer. The embedding model does **not** (AD-054: the
dependency engine needs no embeddings; only opt-in interests and natural-language search use them),
so it is fetched **once, on demand** (`src-tauri/src/embeddings_providers/model_store.rs`):

| What | Host | Endpoint |
|---|---|---|
| Embedding model (`nomic-embed-text-v1.5`, fp16 ONNX + tokenizer, 5 files, ~262 MB) | `huggingface.co`, which redirects to its CDN (`cdn.hf.co` / Xet storage) | `GET /nomic-ai/nomic-embed-text-v1.5/resolve/e9b6763023c676ca8431644204f50c2b100d9aab/{onnx/model_fp16.onnx, tokenizer.json, config.json, special_tokens_map.json, tokenizer_config.json}` (a `Range` header resumes a partial file) |
| ONNX Runtime library (only if missing from the install, e.g. a hand-built binary) | `api.nuget.org` (Microsoft's NuGet package, ~120 MB, holding every platform's library) | `GET /v3-flatcontainer/microsoft.ml.onnxruntime/1.24.2/microsoft.ml.onnxruntime.1.24.2.nupkg`; the package and the one library taken from it are each pinned by SHA-256 (`src-tauri/src/embeddings_providers/ort_runtime.rs`) |

- **What is sent:** plain `GET`s for those fixed public files. No user data, no identifier, no
  file, project or query content: the request is the same for every install.
- **Pinned:** a fixed revision, and every file's SHA-256 and size are compiled into the app. A file
  only gets its final name once it matches; a mismatch is deleted and reported.
- **Trigger:** only when a feature needs embeddings and no copy is on disk: you turn on an interest
  (Settings → Sources), run a natural-language search, or press **Download** in Settings →
  Intelligence. Not when Ollama already serves embeddings or cloud embeddings are on. A copy already
  on disk (an older installer's bundled model, or a previous download) is used and never fetched
  again. Background work never downloads it.
- **Where:** the app cache (`<cache>/models/nomic-embed-text-v1.5-fp16`).
- **Without it:** embeddings come from Ollama if it runs; otherwise scoring and search use keyword
  matching (FTS). The dependency engine (Preemption, Brief facts, Signal's stack changes, MCP) does
  not use embeddings. No network either way.

---

## 4. Never

4DA does **not** do any of the following — verifiable in source and via Wireshark:

- **No crash reporting.** The previous third-party crash reporter (Sentry) was **removed entirely**.
  In its place, you can export a **local, scrubbed diagnostic bundle on demand** (Settings → Privacy
  → Export diagnostics). It is assembled from the on-device log tail, scrubbed of usernames and
  secret-shaped tokens, **written to disk**, and **never transmitted** — you choose whether to attach
  it to a bug report (`src-tauri/src/diagnostics.rs`).
- **No telemetry / analytics.** Zero usage tracking. All telemetry/metrics tables are **local SQLite
  only** and never leave the machine.
- **No phoning home.** The only 4DA-operated endpoints are the user-initiated `4da.ai` license
  recovery (§2e) and, for subscription keys near expiry only, the key-only renewal (§2k). There is
  no background 4DA backend receiving data, and free or lifetime installs never contact `4da.ai`.
- **No raw-content transmission (by default).** Project files, source code, file contents, and git
  history never leave your machine. Not the text of your files, not your commit messages, not your
  diffs. **One opt-in exception:** if you turn on `allow_cloud_embeddings` (off by default), the
  chunks of local file text 4DA indexes as context (READMEs and other indexed files) are sent to
  `api.openai.com/v1/embeddings` to be embedded — see the table below.
  Enforced by `scripts/check-privacy-egress.cjs`, which fails the build if a raw-content column is
  read outside the modules that mine and store it — because until 2026-08-28 this bullet was wrong:
  the LLM reranker was including your five most recent commit messages in the context summary it
  sends to your configured cloud provider, and it is on by default. That is removed, and the gate
  exists so the claim is tested rather than asserted.
- **No local paths.** Prompts name your projects by short labels (`4da/relay`, `documents/navcal`),
  never by absolute path. Every prompt passes `src-tauri/src/privacy_egress.rs` at the LLM client
  boundary, which rewrites your home directory, configured context directories and detected project
  roots to those labels — whichever module built the prompt, including ones written later (a test
  fails if an LLM entry point skips it). Until 2026-09-10 the AI briefing named affected projects by
  absolute path, so a project under your home directory would have sent your OS username.
- **What IS derived from local content and does leave, when the relevant feature runs.** This list
  is exhaustive; if you find something not on it, that is a bug, not an omission.

  | Destination | What it receives | Why |
  |---|---|---|
  | `registry.npmjs.org` | your npm package names, unless Registry lookups is off; never a private one (§2o) | release / version intelligence (§1b) |
  | `pypi.org` | your Python package names, on the same terms | as above |
  | `crates.io` | your crate names, on the same terms | as above |
  | `static.crates.io` / `registry.npmjs.org` (§1e) | the crate / package name and the new public version of a graded release — never your installed version | the release card's "what changed" |
  | `api.github.com/repos/{owner}/{repo}/releases` (§2m) — **only with `github_release_notes = true`** (off by default) | the GitHub repository of a dependency whose package shipped no usable changelog for a graded release | the release card's "what changed" |
  | `registry.npmjs.org` / `crates.io` / `pypi.org` registry release check (§2c) | the name of each package with a version-confirmed advisory, of each installed package that pins such a copy (npm, crates.io, PyPI), and (npm) of each dependency a vulnerable package's releases hold through a narrow range — name only; not while Registry lookups is off, never a private name (§2o) | no fix target names a yanked or deprecated release; the parent release that fixes a nested advisory is named; an npm fix target is judged by what it installs (D-4) |
  | `registry.npmjs.org` full packument (MCP `dependency_check`, §2j) | the npm package name being checked — name only | release vetting |
  | `crates.io/api/v1/crates/{crate}/versions` (MCP `dependency_check`, §2j) | the crate name being checked — name only | release vetting |
  | `proxy.golang.org` | your **full Go module paths**, except private ones (`GOPRIVATE` and the rest of §2o); none while Registry lookups is off | as above |
  | `api.github.com/advisories` | your ecosystem names | advisory matching |
  | `api.github.com/search` | your languages | repo discovery |
  | Reddit | the subreddits you follow | feed fetch (Lemmy and Mastodon use fixed instances and tags — nothing of yours is sent) |
  | Stack Overflow | your tags | question fetch |
  | your configured LLM provider | dependency **names** (and, for the AI brief, the **installed and fix versions** of vulnerable or outdated ones), short project labels, git-derived work **topics**, declared interests, and the titles of items you saved — nouns and version numbers, never your prose | rerank + briefing (BYOK, off unless you supply a key) |
  | `api.openai.com` `POST /v1/embeddings` (§2a) — **only with `allow_cloud_embeddings = true`** | the text being embedded, **including chunks of text from your local files** (the `context_chunks` 4DA indexes: READMEs and other indexed context), plus item text | cloud embeddings (off by default; never enabled by setting a key alone) |
  | your own coding agent (§2n) — only after you click a hand-off **and** press Enter in that agent, which then sends it to its provider under your account | dependency names, installed and fix versions, advisory IDs, a short project label — never advisory text, never your source code | agent hand-off |
  | your SMTP server (§2l) — only if you configure digest email | SMTP credentials + the digest (item titles, links, scores, the topics of yours they matched); **unencrypted if `use_tls = false`** | digest email |

  Go module paths are the sharpest edge here: a private module path such as
  `github.com/yourcompany/internal-service` would disclose the organisation and repository name to
  Google's module proxy. 4DA never sends a module that matches `GOPRIVATE`, `GONOPROXY` or
  `GONOSUMDB` (the same settings the `go` command uses to keep it private), that a `go.mod`
  replaces with a local directory, or that a `go.mod` on this machine declares
  (`registry_privacy.rs`, §2o). To send no module path at all, turn off **Settings → Privacy →
  Registry lookups**. Advisory matching sends nothing either way (§2c); the MCP server's tools are a
  separate program with their own rules (§2j).
- **No device fingerprinting.** License validation sends the key only (§2d).
- **No cookies, no tracking pixels, no third-party scripts.** The frontend loads zero external
  resources.
- **No accounts required** to run the app. No social/share integrations.

---

## 5. Not 4DA's code: the Windows webview runtime

On Windows, 4DA's window is drawn by **Microsoft Edge WebView2**, the browser runtime built into
Windows and shared by other apps. It runs as `msedgewebview2.exe` processes and makes its own
connections to Microsoft, independently of anything 4DA's code does. Microsoft documents that
WebView2 collects required and optional diagnostic data, keeps itself updated, and sends crash dumps
to Microsoft ([Data and privacy in WebView2](https://learn.microsoft.com/microsoft-edge/webview2/concepts/data-privacy)).

- **Observed (2026-10-13, Windows 10, 4DA running):** `msedgewebview2.exe` held HTTPS connections to
  `2620:1ec:33:2::11` (the Microsoft Edge front-end range behind `*.msedge.net`) and
  `2603:1016:401:302a::2` (Azure). The system DNS cache at the time also held Edge update and
  component hosts (`msedge.api.cdp.microsoft.com`, `msedge.b.tlu.dl.delivery.mp.microsoft.com`) and
  `c.bing.com`; the DNS cache is machine-wide, so those may equally come from Microsoft Edge itself.
- **What 4DA sends through it:** nothing. The webview's CSP allows no network host (below), so 4DA's
  interface code cannot open a connection; every request 4DA makes comes from the Rust backend and
  is listed in §1–§3.
- **SmartScreen is off in 4DA's webview.** WebView2 turns Microsoft Defender SmartScreen on by
  default (Microsoft says it sends information about the content a webview loads to Microsoft).
  Tauri's webview layer, wry, starts WebView2 with
  `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection` whenever the app sets no browser
  arguments of its own (wry 0.57.1, `src/webview2/mod.rs`, the `additional_browser_args` default);
  4DA's release build sets none, and the debug build repeats the same flags
  (`src-tauri/src/dev_inspection.rs`). The webview only loads the app's own bundled pages; article
  links open in your default browser (`tauri-plugin-opener`), whose own SmartScreen setting applies
  there.
- **Crash dumps:** if a WebView2 process crashes, Windows sends its minidump to Microsoft unless the
  app enables WebView2's custom crash reporting. 4DA does not enable it today.
- **How to limit it:** Microsoft's documented control for WebView2's *optional* diagnostic data is
  Windows **Settings → Privacy & security → Diagnostics & feedback → Diagnostic data**; required
  data is collected regardless of that setting. A firewall rule blocking `msedgewebview2.exe` would
  not affect 4DA's features (its interface needs no network), but it applies to every app that uses
  WebView2 and also blocks the runtime's own security updates.
- **macOS and Linux** use the system WebKit (WKWebView / WebKitGTK). Their background traffic has
  not been measured for this document.

---

## Content Security Policy (CSP)

The Tauri webview enforces a strict CSP (`src-tauri/tauri.conf.json` → `app.security.csp`). The
`connect-src` for the frontend is exactly:

```
connect-src 'self' ipc: http://ipc.localhost
```

That is the app's own bundled assets and Tauri's IPC bridge to the Rust backend — **no network
host at all**. The webview cannot reach the internet: any JavaScript `fetch`, XHR, WebSocket or
EventSource to any outside host (including `localhost` services such as Ollama) is blocked by the
webview engine. `img-src` is `'self' data:` and `script-src` is `'self'`, so no remote images or
scripts load either. **Every outbound connection in this document is made by the Rust backend**,
and the tables above are the complete inventory of it.

In development only (`pnpm run tauri dev`), `app.security.devCsp` applies instead: the same policy
with `ws://localhost:4444 http://localhost:4444` added to `connect-src` so Vite's hot-reload
can reach the local dev server. Release builds use `csp`, never `devCsp`.

---

## Deep link protocol

- **Scheme:** `fourda://` — inbound only, lets external apps open 4DA to a specific view. No outbound
  network calls.

---

Everything above is verifiable: read the cited source files, or run Wireshark while 4DA is open and
match every connection made by the `fourda` process against this manifest (on Windows, the
`msedgewebview2.exe` processes are Microsoft's runtime, §5).
