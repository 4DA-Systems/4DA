---
layout: docs.njk
eyebrow: "How it works"
title: "How it works — 4DA Docs"
description: "How 4DA gets from the lockfiles on your machine to a named fix: find, match, fix, tell. And how the optional news reading is scored."
permalink: "/docs/how-it-works/"
templateEngineOverride: md
---

# How it works

4DA reads the lockfiles across your projects, checks the exact installed versions against OSV advisories and registry releases, and names the fix. It does this in four stages. The reading, the matching and the fix computation run on your machine; **[Privacy & BYOK](/docs/privacy/)** lists what goes out.

```
Lockfiles in every project            OSV advisories      Registry releases
npm · pnpm · Yarn · Bun · Cargo        (local mirror)      npm · crates.io · PyPI · Go
Python · Go
        |                                   |                     |
        v                                   v                     |
  Local inventory  ------------->  Version-confirmed match        |
  exact versions, dev / transitive          |                     |
                                            v                     v
                                   Fix target: smallest clean release
                                            |
                                            v
                                   Fix path: refresh or parent upgrade, and the command
                                            |
                                            v
                        Brief · Preemption · Signal · your coding agent (MCP)
```

## 1. Find

4DA walks the folders you give it and reads every lockfile it supports: `Cargo.lock`, `package-lock.json`, `npm-shrinkwrap.json`, `pnpm-lock.yaml`, `yarn.lock` (classic and Berry), `bun.lock`, `poetry.lock`, `uv.lock`, `pdm.lock`, `Pipfile.lock`, `requirements*.txt` and `go.mod`/`go.sum`, plus early `Gemfile.lock` and `composer.lock`.

Files it cannot read yet (`bun.lockb`, Maven, Gradle, .NET and others) are listed as not covered, never silently dropped.

## 2. Match

Advisories come from a local mirror of OSV, re-synced once it is more than six hours old, so checks keep working offline. A finding means the exact version in your lockfile is inside the advisory's affected range. Dev-only and transitive copies are labelled.

A result is only called clear when that mirror is fresh. When it is not, the answer is "unknown". Malicious-package reports (OSV `MAL-` entries) are flagged as "remove or replace", with no version to upgrade to.

## 3. Fix

Each finding names the smallest release that clears every known advisory on that package. Yanked and deprecated releases are skipped, and so is any release that pins a still-vulnerable dependency. A new release waits three days before 4DA suggests upgrading to it, so a compromised publish can be caught and pulled first.

For a transitive copy, 4DA reads the lockfile edge or the parent's installed manifest to decide whether a lockfile refresh reaches the fix or which direct dependency has to move, and names the command (`pnpm update --depth Infinity`, `npm update`, `yarn up -R`, `cargo update --precise`). When only semver rules are left to go on, it says so.

The app and the MCP server compute the target and the route with one set of rules, held equal by shared rule vectors that both run in CI.

## 4. Tell

- **Brief** answers "anything I need to do today?"
- **Preemption** is the worklist, with the Upgrade Plan. Blind Spots and Learning Opportunities are views inside it.
- **Signal** shows what changed in your stack: security fixes and releases for the packages you have.
- **The MCP server** gives your coding agent the same answers before it edits a manifest. See **[MCP server & agents](/docs/mcp/)**.

How each of these is measured (the conformance corpus, the fix-path replay and the agent test) is in the [README](https://github.com/4DA-Systems/4DA#measured-not-asserted), with the commands to re-run them.

## When interests are on: news scoring

Reading developer news is optional and off on a new install (see **[Sources](/docs/sources/)**). Dependency findings never go through the scoring below.

When you turn interests on, each item is scored against your projects on four axes: semantic similarity to your code, your declared interests, recent git activity, and your installed packages. A fifth axis, learned preference, is reserved and does not score.

An item normally needs two axes to agree. A strong match on one of your own packages, a security advisory confirmed against a dependency, or a breaking release of a runtime dependency can pass on its own. A single weaker axis is capped at 28%. A dozen quality multipliers follow: novelty, depth, title–body coherence, competing technologies, freshness and others.

With a model configured, an LLM then grades the top items on a 1–5 rubric. It is given a short profile: your stack, dependency names, topics derived from recent git activity, technologies you chose against, your declared interests and the titles of items you saved. Source code and commit messages are never sent.

Next: **[The scoring axes](/docs/scoring/)** or **[Sources](/docs/sources/)**.
