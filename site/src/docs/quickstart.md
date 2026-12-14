---
layout: docs.njk
eyebrow: "Start"
title: "Quickstart — 4DA Docs"
description: "From first launch to your first dependency findings and Brief in a few minutes."
permalink: "/docs/quickstart/"
templateEngineOverride: md
---

# Quickstart

This walks the desktop app from first launch to your first findings. For your coding agent, see the **[MCP server](/docs/mcp/)**; it works without the app.

## 1. Scan your projects

On first launch, choose **Scan my projects** and tick or add the folders that hold your code. 4DA reads the lockfiles and manifests in them, such as `package-lock.json`, `pnpm-lock.yaml`, `Cargo.lock`, `poetry.lock`, `requirements.txt` and `go.mod`, and builds one inventory of the exact versions installed across every project. When the scan finishes it shows how many projects and dependencies it found, by ecosystem.

It reads npm, pnpm, Yarn, Bun, Cargo, Python and Go lockfiles today, with early support for Ruby and PHP; Maven, Gradle and .NET projects are not covered yet.

The scan runs on your machine and your code stays there. Advisories are matched locally against public OSV archives that 4DA downloads. To check for new releases, 4DA sends package names (never private ones) to the package registries; Settings → Privacy can turn that off. See **[Privacy & BYOK](/docs/privacy/)**.

If you skip the scan, add your folders later in Settings → Projects.

## 2. Read the three tabs

| Tab | What it answers |
|---|---|
| **Brief** | Anything I need to do today? |
| **Preemption** | What is the full worklist, and what exactly do I run? |
| **Signal** | What changed in my stack? |

**Preemption** opens on the **Worklist**. A finding is an advisory whose affected range contains the exact version in your lockfile. Each one names the version that clears it and how the fix lands: a lockfile refresh, or the parent package that has to move. Dev-only and transitive copies are labelled.

**Signal** lists security fixes for the packages you have installed.

The first check reads every package in your lockfiles, so the lists take a little while to fill the first time. After that, 4DA re-syncs its advisory data once it is more than six hours old.

## 3. Free, and what Signal adds

Every version-confirmed finding and its fix is free, with no account and no expiry. A 14-day Signal trial starts on first launch, with no card. Signal adds:

- the **Upgrade Plan**: every fix across your projects in one ranked list
- AI-assessed findings on top of the version-confirmed ones
- new releases and breaking changes in the Signal tab, not only security fixes
- two more Preemption views: **Blind Spots** (dependencies whose coverage is thin) and **Learning Opportunities** (dependencies with security fixes, breaking changes or new releases you have not read about yet)

## 4. Optional: add a model

Nothing above needs an API key. Without a model, the Brief is computed from the same facts and labelled "Computed — no AI narration". To have it written out, add a model you control: your own Anthropic or OpenAI key, any OpenAI-compatible endpoint, or a local model through [Ollama](https://ollama.com/). A written Brief needs a capable one: Sonnet- or GPT-4-class, or a local model of about 70B parameters.

Keys are held in your OS keychain and sent only to the provider they belong to.

## 5. Optional: turn on interests

4DA can also read developer news and score it against your stack. That reading is off on a new install. Turn sources on one at a time in Settings → Sources; **[Sources](/docs/sources/)** lists them.

## 6. Give your agent the same answers

The free MCP server answers "is this version safe to write?" before a coding agent edits a manifest. Setup is one command: **[MCP server & agents](/docs/mcp/)**.

Next: **[How it works](/docs/how-it-works/)**.
