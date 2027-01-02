# Changelog

All notable changes to 4DA will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [1.0.5] - Unreleased

Fixes and dependency updates since 1.0.4. A summary of what you will notice, not the full
commit log.

**Upgrading from 1.0.4:** the database stays on schema 131, so nothing is migrated. On
Windows, the installer removes model files that 1.0.2 and 1.0.3 installed and nothing
reads any more, and a scheduled background refresh that still has Task Scheduler's
default limit is registered again, at a desktop start, with a 30-minute run-time limit.

**Linux: the AppImage and the `.deb` start where 1.0.4 stopped.** Up to 1.0.4 the app
looked for WebKitGTK and GTK with `ldconfig` before opening its window, and exited with
"Missing required system libraries" in two cases where the libraries were present: the
AppImage on a system with no WebKitGTK of its own (the AppImage carries one), and the
`.deb` on Debian, where `ldconfig` is not on a normal user's PATH. That check is gone. The
AppImage needs FUSE 2; [LINUX.md](LINUX.md) has the install line for each distribution.

### Security

- serde_json 1.0.157 fixes RUSTSEC-2026-0649 and RUSTSEC-2026-0650.
- lettre 0.11.26 fixes RUSTSEC-2026-0665, -0666, -0667, -0668 and -0669. 4DA sends the
  emailed digest over lettre's SMTP transport, which the SMTP command injection, header
  injection and line-ending advisories among them are about.
- calamine 0.40.0. RUSTSEC-2026-0628 (unchecked offsets in the `.xls`, `.xlsb` and `.ods`
  readers) is fixed from 0.39.0. 4DA opens `.xlsx` workbooks only.
- curve25519-dalek 5.1.0 fixes RUSTSEC-2026-0620.
- jsonwebtoken 12, compiled only into builds with the `enterprise` feature, takes rsa
  0.9.10 (RUSTSEC-2023-0071), crypto-bigint 0.5.5 (RUSTSEC-2026-0387) and
  curve25519-dalek 4.1.3 out of the app's lockfile.
- rustix 1.1.6 clears the RUSTSEC-2026-0486 warning.
- A library built for another CPU is never handed to ONNX Runtime at start-up. In 1.0.4
  the CPU check ran when the app fetched the library, but not on a bundled or cached copy
  picked at start-up.
- Build and site tooling, none of it part of the installed app: cross-spawn 7.1.2
  (GHSA-ghv9-86vm-4v8m), minimatch 11.0.10 (GHSA-c859-jr93-m5j4, GHSA-g3hv-75wg-m249) and
  ws 8.23.1 (GHSA-37g9-w4hg-h9qr).
- For anyone who builds 4DA from source: the development server listens on this machine
  only. `vite.config.ts` bound it to every network interface, and GHSA-p4f5-76q4-ffq7
  (2026-12-16) is remote code execution through a Vite dev server reachable from the
  network. Vite is 8.3.7, which fixes it. The installed app never ran this server.

### Privacy and networks

- An install without the ONNX Runtime library downloads it from Microsoft's NuGet package
  (`api.nuget.org`), since the GitHub release assets 1.0.4 pointed at are gone. The
  package and the library inside it are each checked against a pinned SHA-256, and the
  download is capped at 128 MiB.
- The Brief's new exposure line (package, installed version and project label) is sent to
  the AI model you configured for the written summary whatever the "titles only" setting
  says, as the summary's security alerts already were. Item text still follows that
  setting.
- GitHub Advisories are read at most once an hour, where every refresh (every 10 minutes
  by default) read them before. The API allows 60 unauthenticated requests an hour for
  the whole IP address, and on the old rhythm the source was refused on each of seven
  days measured. A source that answers with a rate limit is also left alone for the wait
  it announces, where 4DA used to try again at the next refresh. `NETWORK.md` now says
  when each source is really read.

### Brief

- Each registry advisory in the morning Brief carries its computed exposure: the installed
  version and project it affects and the release that fixes it, or that every installed
  copy is outside the advisory's range, that no scanned project has the package, or that
  exposure could not be checked. It is the verdict Preemption already uses. The line
  shows under the item's title, amber when you are affected.
- The written summary is given that line and each item's age, so it no longer has to
  infer from a sample of your dependencies whether an advisory reaches you.
- An advisory with no publish date ages from the day 4DA first stored it, so it leaves the
  Brief after 30 days like every other item instead of coming back.
- The Brief keeps an escalating chain only when it is tied to a dependency you have
  installed.
- The morning Brief no longer arrives five minutes late. Its check for a recent analysis
  could not read the time the analysis had stored, so every morning it ran one more
  analysis and then waited the full five minutes for a result it already had. The same
  misreading made the Signal Terminal's status answer (`/api/status`) give a raw timestamp
  as `last_analysis`, where "5m ago" was meant.

### Settings

- Google Gemini is in the AI provider list and among the popular endpoints. It uses the
  OpenAI-compatible provider with Google's endpoint; you supply the API key and the model
  name.
- While Gemini is selected, Settings shows that on Google's free tier Google may use what
  you send to improve its products and human reviewers may read it, and points to a paid
  key. The notice is translated into all 13 languages.
- A wrong Gemini key is reported as invalid. Google answers it with HTTP 400, which the
  key check read as a working key.
- The configuration reference (`docs/CONFIGURATION.md`) is rewritten from the settings the
  app reads. The old page gave the wrong folder for `settings.json` on Windows, macOS and
  Linux, and described top-level key fields, nine settings blocks and a logging variable
  that 4DA never read; a key written there by hand was ignored. The page now lists every
  setting with its default and range, says where API keys are kept, and a test fails the
  build when the page names a key the code does not read or leaves a setting out.
- The setup guide and the Linux guide give the real folders for logs and the database.
- The API reference (`docs/API_REFERENCE.md`) no longer lists commands by hand. It listed 40
  with their signatures, and 26 of them did not exist in the app. The page now says what is
  supported (the MCP server) and where the app's internal commands are defined, and a test
  fails the build when a page under `docs/` shows a call to a command the app does not
  register.
- The features guide and the getting-started page describe the current app. Both still
  described the news reader of early builds: they said a model was required, and the
  features guide did not mention dependency findings at all.

### The app

- A desktop start no longer waits for a routine database integrity scan. When the last
  check is merely more than 24 hours old, the window opens first and the scan runs once,
  about 10 minutes later, on a read-only connection. Every other reason to check (no
  record of a check, a replaced file, an unclean exit) still runs before the window.
  Damage found by the later scan is logged and reported in start-up health, and the next
  start runs the full check; the later scan never renames, restores or recreates the
  database.
- One background refresh run has a 20-minute budget. Past it, the remaining steps are
  skipped and named in the log, and the run exits cleanly. On Windows the scheduled task
  is registered with a 30-minute run-time limit in place of Task Scheduler's 72-hour
  default, so one stuck run can no longer block the runs after it for hours.
- The active-topic job no longer deadlocks on a topic whose embedding is cached in the
  database but not in memory. In 1.0.4 that could stop database maintenance and the rest
  of the background work until the app was quit.
- Three start-up clean-ups, the purge of excluded projects among them, wait for another
  writer instead of failing with "database is locked".
- Windows: an uninstall after an upgrade removes the model files older versions
  installed, where 1.0.4 left them in the install folder. User data and the download
  cache are separate folders and are not touched.
- The STREETS lessons are gone from the app and from 4da.ai. No screen has shown them since
  the Playbook tab was removed, but every installer still carried 108 lesson files (about
  10 MB). On Windows an upgrade deletes the copies older versions installed.
- Tauri 2.12.7, sysinfo 0.40, scraper 0.29, notify 9 and fastembed 7.8.2, with embeddings,
  scraping, file watching and the instance lock behaving as before.
- Before a release is published, the install-and-launch check now also upgrades a Linux
  `.deb` from the previous release, starts the AppImage on a machine with no system
  WebKitGTK, and fails when a Windows upgrade or uninstall leaves an older release's
  files behind.
- The daily calibration store is one database transaction. As about 3,500 separate
  commits it held the write lock on and off for up to 76 seconds, and other writers
  (the Upgrade Plan snapshot among them) failed with "database is locked".
- A source with one endpoint (GitHub Advisories, OSV, PyPI, crates.io) keeps its health
  record across restarts. A start-up clean-up deleted it every time and the next refresh
  wrote it back, so Blind Spots could say such a source had not been checked yet.

### Team relay

- The relay refuses to start with an empty `JWT_SECRET`, and its lockfile takes ecdsa
  0.17.1, which fixes RUSTSEC-2026-0675.

## [1.0.4] - 2026-11-24

The release that makes 4DA the dependency engine the site describes. A summary of what you
will notice since 1.0.3, not the full commit log.

**Upgrading from 1.0.3:** the database migrates from schema 124 to 131 on first launch, each
step in its own transaction, after a backup (`4da.db.backup.v124`). Your dependencies,
advisories, saved items and settings carry over (a test now opens a real 1.0.3 database
and checks exactly that). Interest feeds (news sources) are switched off by the upgrade, as
on a new install; turn the ones you want back on in Settings, and their items return
unchanged. Every advisory ecosystem re-syncs on the first cycle.

**The download is much smaller.** The local search model (about 260 MB) is no longer in
the installer. The dependency engine does not need it; it is downloaded once, every file
checked against a pinned SHA-256, only when you turn on interests or natural-language
search.

**Intel Macs: no built-in local embeddings.** ONNX Runtime publishes no Intel macOS build
of the version 4DA needs, so the Intel build ships without it and says so. Everything else
works, and Ollama provides embeddings if you run it. (1.0.3's Intel build carried a library
for the wrong CPU, so this was already the case, silently.)

**Linux: the first release that starts.** Every Linux build up to 1.0.3 stopped at
launch: the check that keeps a second copy from opening asked the session bus for a name
it does not accept. 1.0.4 uses a valid one.

**The Windows installer in this release is not code-signed.** Verify its SHA-256 against
`SHASUMS256.txt` before running it. macOS is signed and notarized; Linux is unaffected.

### Security

- Dependencies updated to clear published advisories that 1.0.3 carries, among them
  rustls-webpki, webpki-roots, libsqlite3-sys (rusqlite 0.41), tokio, ctutils, rustls,
  ammonia, rmcp, zip, lettre (six SMTP advisories), quinn-udp and url.
- The ONNX Runtime library is pinned by SHA-256 when it is bundled and when the app
  downloads it, and a library built for another CPU is never loaded.
- The HTML digest escapes everything it prints. The OS keychain is the source of truth for
  API keys.

### Privacy and networks

- Advisory matching sends nothing about your dependencies. 4DA downloads the public
  advisory archive for each ecosystem and matches it on your machine; the request that
  sent every dependency name to OSV.dev is gone.
- Settings > Privacy > Registry lookups switches off every request to npm, crates.io,
  PyPI and the Go module proxy. Advisories are still matched, and Preemption says that
  release checks are off.
- Private packages are never looked up, whatever that switch says: private npm scopes and
  registries, `GOPRIVATE` modules, crates from git, a path or another registry, and
  Python packages from an index other than PyPI.
- Corporate networks: every outbound request uses the operating system's certificate
  store, and a proxy set as `network.proxy_url` in `settings.json`.

### The dependency engine

- Three tabs. Preemption is the worklist; Blind Spots and Knowledge Gaps are its sub-views.
- One lockfile reader for every stack: Go build lists, Yarn Berry, Bun, uv, Pipfile, nested
  npm copies, PEP 735 dependency groups and more, with nothing dropped silently.
- The Upgrade Plan names, for each advisory, the release that clears it, whether a lockfile
  refresh is enough or which parent to upgrade, and the command to run. It never
  recommends a yanked or deprecated release, never introduces a new advisory, and says when
  a fix is blocked upstream.
- "Fix with Claude Code" hands a finding to your own coding agent.
- Dependencies 4DA found but could not check are named and counted per project, so a partly
  checked stack is never shown as clean.
- A failed advisory refresh, a failed database read or an unreadable inventory shows as an
  error, never as an all-clear or a fresh check.
- Malware advisories are named as malware; maintenance notices are listed but never block.
- The Upgrade Plan expires with the advisory data it was built from, so a plan made from
  old data is never shown as current.
- An installed copy with a known advisory is shown even when its project is dormant, with
  the install command that fixes it.
- Advisory matching reads version ranges that an advisory lists out of order, grades an
  advisory by its highest valid CVSS score, honours Python's exclusive comparisons, and
  reads `npm-shrinkwrap.json` ahead of `package-lock.json`, as npm does.
- The critical banner and Preemption share one list of dismissals. A dismissal expires
  after 7 days and can be undone. Preemption cards no longer show a confidence percentage.
- The header shows when your stack and the advisories were last checked, and turns amber
  after 24 hours or a failed check.
- Search finds a package's own advisories first.

### Brief and Signal

- The morning Brief always goes out: when the AI summary abstains or fails, the facts view
  is sent instead. At most three automatic briefs a day.
- An offline first run gets the facts brief. After a rescan that changes nothing, the
  Brief says when your projects were rescanned and that nothing new needs action.
- Signal leads with what changed in your stack; reading news is opt-in (interests).

### The app

- Updates: the app checks every 6 hours and when you return to its window, shows download
  progress, says why an update failed, and restarts into the new version. The last check
  and any error are shown in About.
- 4DA steps aside while a game, VR session or presentation is using the machine.
- Started at sign-in, 4DA waits in the system tray instead of opening a window. The
  setting "Keep running in background" is now "Keep the window ready when closed" and
  says what it does: 4DA keeps running in the tray either way, and Quit on the tray icon
  stops it.
- A hung or failing background job can no longer stop the others, and dependency checks
  run first in every cycle. A settings file that cannot be read is never overwritten.
- The first-run scan shows what it found for each ecosystem. Translating with a cloud AI
  model asks for your consent first.
- Hidden windows stop rendering, and the scheduled jobs no longer freeze the app.
- Backend errors read as sentences; paywalls say exactly what is gated.
- Saved items are kept by retention.
- A clean quit releases the instance lock; a reused process id no longer blocks launch.
- One icon in the system tray or menu bar, where there were two.
- Every release is now installed and started on clean Windows, macOS and Linux machines,
  and upgraded from the previous release on Windows and macOS, before it is published.

## [1.0.3] - 2026-10-05

Curated highlights of the work since 1.0.2 — a selection, not an exhaustive commit log.

**Upgrading from 1.0.2:** the database migrates from schema 113 to 124 on first launch. A
backup (`4da.db.backup.v113`) is written before migrating, and every migration step runs in
its own transaction. The scoring pipeline moves from version 27 to 38, so the first launch
re-scores everything 4DA already holds; expect the first analysis to take longer than usual.
Going back to 1.0.2 afterwards is refused with a clear message rather than risking the
upgraded database.

**The download is larger (Windows installer ~280 MB, up from ~125 MB).** The offline
embedding model is now nomic-embed-text v1.5 — the same model Ollama serves — bundled so
that local and Ollama embeddings share one vector space and work with no network. It is
the bulk of the size.

**The Windows installer in this release is not code-signed.** Windows code signing is
still being set up. macOS is signed and notarized as normal; Linux is unaffected. Verify
the SHA-256 against `SHASUMS256.txt` before running the Windows installer.

### Signal

- **No monthly renewal chore.** A Signal subscription key now renews itself inside the app
  shortly before it expires; the app sends only the key it holds, and the subscription's
  status at the payment processor decides the answer. The key from the purchase email keeps
  working for the life of the subscription — pasting it on a new computer exchanges it for
  the current one. Once the app has renewed on its own, the monthly key email stops.
- Subscribers can cancel and update their card themselves from the billing portal linked
  on the Signal page, the purchase confirmation and the terms.
- Release cards say what changed, read from the package's own registry archive.
- The Signal view is organised into three lanes: Your stack, Worth knowing, More.
- A newer release supersedes older announcements of the same project; a release story
  appears once, not once per source that carried it.

### First run

- Every step of onboarding now says what went wrong and offers a way on — no step can
  leave you on a spinner or an empty card. Model downloads, taste-test calibration, stack
  detection, interest edits and finishing setup all report failures and offer Retry.
- Importing an API key from an environment variable keeps the imported key (it was
  overwritten by its own display placeholder).
- A detected local OpenAI-compatible server (LM Studio, llama.cpp, Jan) can be picked
  directly and is saved with its address and loaded model.
- A failed Ollama model download is reported as failed; it used to be reported as
  complete when Ollama returned an error mid-stream.
- The first-analysis countdown follows the analysis's real progress.
- The taste test, celebration insights and remaining labels are translated in all 13
  languages.

### Brief, Preemption and Blind Spots

- The Brief is written from computed facts, shown on its tab, once a day, saying only what
  changed since the last one (AD-050).
- A Cargo advisory matches only when your build compiles the code it names, and the brief
  names the parent release that brings a vulnerable copy in (AD-051).
- Upgrade plans give per-project, per-line targets and a machine-readable work order that
  the MCP server's `upgrade_planner` reads.
- Pinned is not installed: transitive dev-only scope comes from the lockfile graph, runtime
  exposure ranks above dev-only, and live install drift shows on Preemption.
- The package registries watch your declared dependencies (npm, PyPI, Go, crates.io,
  Stack Overflow) rather than a fixed popular list.

### Feed and scoring

- An LLM judge, measured against labelled data for the first time, decides admission for
  low-yield sources and RSS; it runs on a local model sized to your GPU when one is
  configured, with your project cards as context.
- News leaves the live list after 21 days; Reddit, Lemmy and YouTube no longer enter the
  feed.
- After a restart the feed shows what it showed before.
- One security truth across surfaces: one vulnerability, one severity, and only exposed
  installs are findings.

### Privacy and security

- The "titles only" setting now reaches every cloud prompt that carries article text,
  including the ingest judge.
- A scanned project can no longer configure the tools 4DA runs on it.
- Signal Terminal cross-site-scripting closed at the sink.
- Team sync fails closed when the team key is missing instead of encrypting under zero
  bytes.

### Accessibility

- Dialogs keep keyboard focus inside them: Tab and Shift+Tab no longer slip to the page
  behind Settings, the setup wizard, the keyboard-shortcuts sheet or the team invite —
  including when the last button is disabled or focus had landed on plain dialog text.
- Escape in the team-invite dialog closes just that dialog, not all of Settings.

### Windows and reliability

- A failure in the "Your stack" settings section stays in that section instead of
  replacing the whole Settings dialog, and Preemption errors read as messages rather than
  raw program errors.

- Background work no longer opens console windows over the screen.
- Windows reports a large GPU's real VRAM instead of a saturated 4 GB.
- The dependency backfill no longer freezes the window during startup.
- A migration that would empty a child table is refused rather than committed, and
  quarantining a database now requires evidence of corruption.
- Claude 5 models answer instead of returning nothing; Sonnet 5 is the default.

### MCP server

- `@4da/mcp-server` now lives in its own repository
  ([4DA-Systems/4da-mcp-server](https://github.com/4DA-Systems/4da-mcp-server)) and is
  released from there; this desktop release no longer publishes it.

## [1.0.2] - 2026-08-30

Supersedes 1.0.1, which was tagged and built but never published: a syntax error in the
release workflow’s Windows verification step failed the job after the installers had already
been produced. No 1.0.1 artifacts were ever released. The contents below are that same body
of work, plus a gate (`scripts/check-workflow-shell-syntax.cjs`) that parses every inline
workflow script so a shell typo cannot reach a release tag again.

### Fixed since the 1.0.1 build (2026-08-30 live audit)

Eleven defects found by a full live audit of the running app and MCP server, all fixed and
regression-tested before this release:

- The first analysis after a cold start could fail with a spurious timeout while the app
  was still warming up, leaving an error banner that never went away. The timeout budget
  now survives startup contention, and a completed analysis clears its own stale failure
  banner (other errors still stay until dismissed).
- Source health showed raw placeholder keys (`ui:health.daysAgo`) instead of times; all
  health strings now translate in every language.
- A phantom deprecated `vscode` dependency (an editor-provided module, never installable)
  polluted every dependency surface; host-provided modules are now recognized as such.
- The Blind Spots list could show the same dependency twice under drifting ecosystem
  labels; entries now merge under one canonical registry label.
- The reading feed could flood with years-old security advisories newly imported by a
  backfill; historical advisories stay in the security tools, not the feed.
- MCP server: CVEs are attributed to the exact scanned package instance — a safe direct
  dependency is no longer blamed for a vulnerable transitive twin, per-instance versions
  are no longer clobbered by name-keyed caches, and knowledge gaps resolve installed
  versions before grading, so long-patched advisories no longer read as critical.
- An empty morning brief no longer invokes AI synthesis (nothing to ground a narrative
  in means nothing is generated), and a background refresh blocked by a version mismatch
  now announces itself in the app’s health banner and the MCP server’s freshness block
  instead of failing silently in a log.

Curated highlights from a large body of work — this is a selection, not an exhaustive
commit log.

**The Windows installer in this release is not code-signed.** SSL.com eSigner rejects
the signing credentials (`the provided authorization grant is invalid, expired, revoked`),
and shipping a current build was judged better than continuing to serve an April build
with known privacy and security defects. macOS is signed and notarized as normal; Linux
is unaffected. Verify the SHA-256 against `SHASUMS256.txt` before running the Windows
installer.

### Changed

<!-- retired-ok: release history — names the demoted mechanism, does not make the retired claim -->
- **Behavioral learning demoted from scoring authority.** Degenerate calibration curves are now refused at both save and load, raw pre-curve scores are persisted alongside adjusted ones, and a uniform-pass circuit breaker halts a curve that stops discriminating. The engagement multiplier is reduced to the item-side community term, the learned gate axis can no longer confirm an item on its own, and both threshold auto-tuners are frozen. A migration purges poisoned calibration samples. Scoring pipeline version 18 → 19.
- Main navigation collapsed to four views — Brief, Preemption, Blind Spots, Signal.
- Blind Spots are ranked by consequence rather than unread volume.
- Briefing rebuilt around a News vs. Standing Conditions split, with a unified cold-boot path; security items no longer duplicate into the feed when already shown in Preemption.
- Embedding model swapped to bge-small-en-v1.5 (INT8) — smaller, faster, and better calibrated than the previous model.
- Briefing synthesis is BYOK-only; the default models are set so the brief narrates out of the box.
- Raw score percentages replaced with qualitative relevance labels.
- Crash reporting replaced with a local-first diagnostics export.
- Cloud embedding is opt-in; local-only is the default.
- Signal trial shortened from 45 days to 14.
- Website moved from Vercel to Cloudflare Pages.

### Added

- **Identity ledger** (schema 112) — every topic and technology ACE holds now carries a stored, inspectable record of *why* it is there, so "why does it think I care about this?" has an answer instead of a recomputed guess.
- **Materialised context matching** (schema 113) — the per-item context match is cached and maintained incrementally against a trigger-tracked corpus generation, with the grounding filter moved into the vector index partition key so the cached value is a true top-K rather than a truncation artifact. Measured on the live corpus: whole-corpus convergence went from 22 days to 3m59s, and a context change that moved 352 of 400 top-3 lists propagated across 53,752 items in 10 seconds instead of 560.
- **Version intelligence** now resolves the installed version at read time — it had never once run.
- A raw-content egress gate (`scripts/check-privacy-egress.cjs`) that fails the build if a raw-content column is read outside the modules that mine and store it.

- **Graph view for Signal** — an interactive map of how content relates, with story-first clustering, semantic satellites, colorblind-safe categories, an in-app detail panel, and remembered layout.
- **Upgrade Plan** — ranked, per-package dependency upgrade planning, surfaced in Preemption, persisted across restarts, and readable from the CLI via `4da plan [--json]`.
- **Ranked evidence chains** explaining why an item scored the way it did, with score reason chips on the feed.
- **Blind Spots "Assess with AI"** — batched LLM triage, auto-assessment when your dependency set changes, a stack coverage map, package watching, and persistent dismissals.
- **Platform-aware dependency relevance**, so advisories for build targets you do not ship are separated out.
- **Transitive and dev-dependency vulnerability surfacing** via a local OSV audit, including an offline ecosystem cache for air-gapped scanning.
- Curated scoring profiles and day-0 content for Java, C#, Ruby, PHP, and native mobile stacks.
- Security floor is never paywalled — OSV preemption stays available on the free tier.
- **Command palette** with deep-link picks, frecency ranking, and a result cache.
- **In-process ONNX embeddings**, bundled for a zero-download cold start.
- **Hybrid BM25 + vector search** with reciprocal rank fusion and context weighting, plus cross-encoder reranking.
- **Mastodon and Lemmy** source adapters.
- **Curated feed registry** of vetted sources with an in-Settings browser and per-feed health, plus access-strategy failover and adaptive throttling.
- **Headless engine** — keeps the database fresh without the GUI, runnable one-shot or as a daemon, with OS-scheduler background refresh and a Settings toggle.
- **Claude Desktop extension and Claude Code plugin manifest**; MCP server upgraded to SDK v2.
- **Light theme**, plus a grouped side-rail in Settings.
- **Instant 14-day Signal trial**, with graceful handling when no AI provider is configured.
- Onboarding: consent-gated local scanning, editable detected interests, a persistent language switcher, and one-click project scan.
- API keys are probed before saving, with an alert if a working key starts failing.
- **Signal Lifetime plan.**
- Opt-in email digest sent through your own SMTP server.
- Hindi and Italian, bringing runtime localization to 13 languages.

### Fixed

- **ACE was scoring against a contaminated picture of the stack.** Six defects, each independently inflating relevance: the dependency scope filter compared POSIX paths and so matched nothing on Windows and failed open; bare subterms could originate a dependency match and then compound; the scoring pipeline's own benchmark fixture was being admitted as context and teaching ACE what the user likes; four support paths outvoted seven primary manifests in the technology weight; unescaped underscores in topic names acted as SQL `LIKE` wildcards when counting corroboration; and the 7-day topic cliff measured file-edit recency rather than stack membership, so touching a file made a topic current and not touching one expired a core dependency. Phantom dependency matches: 1,320 to 0.
- **Git recency measured branch switches, not commits.** `compute_git_recency` read the mtime of `.git/HEAD`, which `git commit` never rewrites — only a branch switch does. Because that value scales dependency-match confidence, anyone working on a long-lived branch decayed toward the floor while committing daily, quietly suppressing the strongest grounding signal in the product. It now reads the reflog, and resolves the real git directory inside a linked worktree instead of scoring it as unreadable.
- **Snooze was broken on every card**, and reported the failure to the user in English regardless of locale. The action was dropped from the IPC payload before it reached the backend, so both feedback commands rejected it and the learning signal was lost entirely.
- The crash screen's primary recovery button was invisible in light theme (white on a light border, roughly 1.3:1).

- **Feed stability overhaul** (2026-08-23 adversarial audit, scoring pipeline v22): background runs now score only new and changed items instead of re-scoring the whole window every 30 minutes; sub-noise score wobble no longer touches durable state; batch-relative ranking factors (cross-encoder, diversity, source percentile) persist separately from the evidence score, so an item's score has a fixed point; and feed evictions without a categorical reason require two consecutive agreeing runs. The 6-hour cliff that crashed fresh community items to exactly 0.50 on schedule is gone, and interest synthesis is deterministic instead of a per-process lottery.
- **Recall repairs from the same audit**: releases of the developer's own dev-tools (vite, vitest, typescript) and family sub-crates (serde_derive-class) now ground properly; scoped npm packages and Go module paths survive advisory matching; Go standard-library and toolchain advisories are reachable; OSV content queries cover all nine ecosystems instead of two; years-old content is discounted by its published date; and migration stories about the developer's own stack are no longer suppressed as competitor noise.
- **Honest self-measurement**: the high-stakes recall monitor uses the corroborated dependency matcher (it previously reported a permanent 87.5% pseudo-miss-rate from phantom matches); the real-embedding simulation now runs in CI; benchmark quality floors raised to the newly measured levels (score-range 96.5%, security and cold-start 100%).
- Community engagement (favourites, boosts, scores, likes) is now actually ingested for Mastodon, Lemmy, and Bluesky — the "earn it back with engagement" scoring path had no data reaching it.
- Uncorroborated word-chain alerts can no longer carry critical urgency; job-seeker posts join the hiring cap.
- Numerous signal-feed precision failures, including registry release noise that dominated the feed and look-alike package matches.
- Grounding now requires name corroboration before a text match counts, removing phantom critical alerts; several gate count-inflation paths closed.
- CVSS extraction was reading a version-label digit as the severity score.
- A confirmed direct-dependency CVE is now treated as full evidence rather than partial.
- Curation verdicts had no epoch guard, so stale verdicts from a superseded scoring brain persisted.
- Scheduled and headless analysis now persist the feed verdict.
- Cold start no longer shows false assurance, vanity zero-counts, or fabricated accuracy figures on a profile with no feedback; taste-test interests are embedded so the first feed is not empty.
- Unchanged advisories collapse instead of re-alerting daily; ungrounded security alerts cap at advisory level; a misleading "Update" action was replaced with an honest "View advisory".
- OSV advisories were being dropped at intake; C#, PHP, and Dart stacks surfaced no vulnerabilities at all due to an ecosystem mapping gap.
- **The pre-migration backup was deleting itself, leaving migrations with no rollback point.**
- **Keyword search had drifted out of sync with the corpus.** The full-text index was maintained by hand, and the hand-maintenance was incomplete: items whose embedding failed were never indexed at all, edited items kept matching words they no longer contained, and nothing removed an item's index entries when it was deleted — so the first retention run would have made it worse. The index is now maintained by the database itself and is rebuilt once on upgrade.
- Backup pruning only ever collected one naming scheme, so manual pre-migration snapshots and corruption quarantine copies accumulated without limit — roughly 10 GB of them beside a 203 MB database.
- The headless engine did all of the writing and none of the database upkeep, so a machine running without the window open went a full day with no checkpoint, leaving a write-ahead log six times its intended ceiling.
- The re-embed repair pipeline was entirely non-functional.
- Corpus durability: atomic rebuild and collapse detection.
- Out-of-memory crashes in the cross-encoder reranker that killed background analysis.
- UTF-8 character-boundary panics across many modules, including an RSS parsing panic.
- Graph view crash under prototype freezing, an error boundary that locked navigation, and a canvas with no height that never rendered.
- Bounded webview recovery loop; fixed a development cold-boot crash loop.
- Signal tier silently dropped to Free when the settings schema drifted.
- API key loss, addressed with a layered keystore, lazy hydration with backoff, and platform-native credential backends; license recovery gained a multi-layer chain and a recovery banner.
- **Ghost tray icons** now removed on clean exit, with a sweep tool for strays.
- Windows console-window flashes from spawned child processes silenced; notifications now attribute to 4DA rather than the parent process.
- Modals scroll instead of clipping on short windows.

### Removed

- Momentum tab and the vanity metric panels that fed it.
- Evidence tab.
- Playbook tab — STREETS is published on the web instead.
- Tech Radar, superseded by stack intelligence.
- The Artificial Wisdom Engine and all its surfaces.
- The built-in local LLM sidecar (added and removed within this cycle; never shipped in a release). Local AI is Ollama or BYOK.
- "Hours saved" and similar vanity metrics.
- Crash reporting.
- Command Deck, the toolkit micro-tools, the Watches tab, and a large volume of dead components.

### Security

- **Git commit messages were being sent to a configured cloud LLM.** The reranker included the five most recent commit messages in the context summary it uploads, this is on by default once an API key is saved, and the `titles_only` privacy setting did not cover it. `NETWORK.md` stated that git history never leaves the machine; that is now true, and enforced by a gate rather than asserted.
- **The network-disclosure documentation was incomplete.** It claimed OSV package names were the only locally-derived data sent anywhere. npm, PyPI, crates.io, the Go module proxy and the GitHub advisory API all receive package names, and GitHub search, Reddit and Stack Overflow receive languages, subreddits and tags. `NETWORK.md` now carries an exhaustive table, and names the sharpest edge explicitly: a private Go module path discloses the organisation and repository name to Google's module proxy.
- **A licence fast path accepted any non-empty string.** A hand-edited settings file could grant the paid tier permanently, with no signature, no network call and no expiry, because the check short-circuited before the validation cache it claimed to rely on. A non-self-signed key is now usable only when the cache vouches for that exact key by hash, tier and freshness; the same hole in the backup-file recovery path is closed the same way.
- **The SSRF guard could be switched off by a value the frontend controls.** Three call sites skipped internal-address validation whenever the provider was named `ollama`, which disabled the check for any base URL, cloud metadata endpoints included. Validation is now keyed on the host, which also fixes the opposite error: a local LM Studio, llama.cpp or Jan server is exactly as safe as Ollama and was being blocked for not being called Ollama.
- **The repository secret scanner missed every key format the app accepts.** Its pattern stopped at the first hyphen, so current Anthropic and OpenAI project keys were invisible while the audit reported no findings across 1,958 files. Patterns are broadened and moved to a shared, regression-tested module, with a placeholder filter keyed on the matched text rather than the file path — a path exemption would excuse a real key dropped into a test file.
- Atomic-save staging files are now ignored by git. The final settings file was; the temporary file it is written through was not, and it holds the API key and licence key in plaintext for the width of a rename.

- Cleared advisories across the Rust and npm dependency trees, including RUSTSEC-2026-0037, RUSTSEC-2026-0141, RUSTSEC-2026-0187, RUSTSEC-2026-0193/0194/0195, and vulnerable `ws`, `undici`, `esbuild`, `hono`, `lopdf`, `quinn-proto`, and `lettre` versions. Nightly auditing extended to sub-lockfiles.
- **SQL injection in natural language search**, and unparameterized standing queries.
- **Cross-site scripting via an unvalidated URL scheme.**
- Shell-injection and SQL formatting hardening on Linux; macOS hardened runtime.
- SSRF and keychain posture gaps closed.
- Prompt-injection hardening for search synthesis, with an adversarial content filter.
- Prototype freezing for Array, Map, and Set; no-referrer policy.
- Credential-safe project indexing.
- Input validation on IPC command boundaries; webview CSP and plugin isolation.
- Secret scanning across many patterns with layered defense; a private-asset leak gate whose pre-push hook had been scanning the wrong commit range.
- Rate limiting on LLM API usage, enforced by both token count and cost.
- Privacy claims rescoped to match actual behavior, with explicit consent for cloud LLM use and zero-retention defaults where the provider supports it.

## [1.0.0] - 2026-03-08

### Highlights

4DA (4 Dimensional Autonomy) is a privacy-first desktop app that surfaces developer-relevant content from the internet — scored against your actual codebase, running on your machine. No telemetry, no 4DA cloud, no user accounts. First useful results in under 3 minutes after a quick onboarding (pick your stack, add an API key or use Ollama).

### Features

**Intelligence & Scoring**
- 5-axis relevance scoring (PASIFA) evaluates content against your actual codebase and tech stack
- 20 built-in sources: Hacker News, Reddit, arXiv, GitHub, Product Hunt, RSS, YouTube, Twitter/X, DevTo, Lobsters, Stack Overflow, Bluesky, Hugging Face, Papers with Code, CVE, OSV, npm Registry, PyPI, crates.io, and Go Modules
- Taste Test calibration: 15-card interactive session tunes scoring to your preferences
- Developer DNA: auto-detected tech stack profiles your development identity across graduated tiers
- Temporal clustering groups related articles across sources and time
- Novelty detection filters seen-before content and boosts new releases
- Content quality analysis evaluates title quality, content depth, and source authority

**AI Briefings (Free)**
- AI-generated daily intelligence briefings summarize your top signals
- AI-generated weekly digest of the most important developments across all sources

**Intelligence Layer (Signal)**
- Score Autopsy explains exactly why each article received its score
- Natural language queries against your content stream
- Signal cards surface critical and high-priority items above the briefing
- Persistent briefing state with auto-refresh and freshness indicators

**STREETS Playbook (Free)**
- All 7 STREETS modules free on the open web at 4da.ai/streets
- Interactive lessons, templates, and sovereign developer profile

**Developer Tools**
- Essential Toolkit with 7 micro-tools for daily development
- Command Deck with git operations and project management
- Decision Journal for tracking and reviewing technical decisions
- Knowledge gap detection identifies blind spots in your project dependencies
- MCP integration: 14 tools for Claude Code, Cursor, and Copilot

**Privacy & Security**
- Local-first — zero telemetry, zero data collection, no 4DA server
- BYOK (Bring Your Own Key) — API keys never leave your machine
- Local AI via Ollama; optional BYOK cloud models send only what you analyze, to the provider you choose
- Restrictive CSP blocks unauthorized network requests
- Keyword-only mode available without any AI provider

**Localization**
- Full i18n support with built-in translation editor
- Auto-detected locale with manual override
- Translation override system for custom terminology

### Technical
- Built with Tauri 2.0 (Rust) + React 19 + TypeScript + SQLite
- sqlite-vec for local vector search and semantic matching
- 2,435 tests (1,618 Rust + 817 frontend)
- 11MB installer (Windows NSIS)
- Auto-updater with Minisign signature verification
- Standalone CLI binary (`4da`) for terminal workflows
- FSL-1.1-Apache-2.0 license (converts to Apache 2.0 after 3 years)

### Known Limitations
- Ollama required for local AI features (optional — keyword-only mode available without it)
- First analysis may take 60-90 seconds depending on number of configured sources
- Twitter/X source requires API key
