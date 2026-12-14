---
layout: docs.njk
eyebrow: "How it works"
title: "Sources — 4DA Docs"
description: "What 4DA reads: six registry and advisory sources the dependency engine needs, always on, and 16 optional news sources that are off until you turn them on."
permalink: "/docs/sources/"
templateEngineOverride: md
---

# Sources

4DA has 22 source adapters in two classes, and it does not treat them alike.

- **Stack sources (6, always on).** The package registries and advisory feeds. The dependency engine needs them, so they cannot be turned off.
- **Interests (16, off on a new install).** News, social and editorial reading. Each one stays off until you turn it on, and one that is off makes no network calls.

Both lists are in **Settings → Sources**, under "What 4DA reads".

## Stack sources

| Kind | Sources |
|---|---|
| **Package registries** | npm, crates.io, PyPI, Go modules |
| **Security advisories** | OSV, CVE (GitHub Advisories) |

The registry sources ask each registry about the packages your projects use, by name. **Settings → Privacy → Registry lookups** stops those requests, and a private package name is never sent either way. The OSV source makes no request of its own: it reads the advisories that 4DA's local OSV mirror has already matched against your lockfiles.

## Interests

| Kind | Sources |
|---|---|
| **Community** | Hacker News, Reddit, Lobsters, DEV, Stack Overflow, Lemmy |
| **Code** | GitHub |
| **Research** | arXiv, Papers with Code, Hugging Face |
| **Social and video** | X (with your own API key), Bluesky, Mastodon, YouTube |
| **Launches** | Product Hunt |
| **Your own** | RSS and Atom feeds |

An interest that is on is fetched directly from its public endpoint; there is no 4DA-operated relay in between. Reddit, Stack Overflow and GitHub search see the subreddits, tags and languages you follow.

Each item is then scored against your projects, and it normally needs two independent signals to be shown: **[The scoring axes](/docs/scoring/)**. Scoring news uses the search model, so turning on your first interest downloads it once (about 260 MB). The dependency engine does not use it.

## RSS feeds

With the RSS interest on, 4DA reads a curated catalog of developer feeds, any of which you can switch off in Settings, plus any feed you add. A feed you add is scored like every other source.

The complete list of hosts and requests, with source references, is in [NETWORK.md](https://github.com/4DA-Systems/4DA/blob/main/NETWORK.md).

Next: **[The scoring axes](/docs/scoring/)** or **[Privacy & BYOK](/docs/privacy/)**.
