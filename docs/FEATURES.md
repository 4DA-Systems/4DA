# 4DA Features Guide

4DA knows every dependency on your machine and tells you — and your coding agent — what changed and exactly what to run. Privately, locally.

It reads npm, pnpm, Yarn, Bun, Cargo, Python and Go lockfiles today, with early support for Ruby and PHP; Maven, Gradle and .NET projects are not covered yet.

This page lists what the app does. The [README](../README.md) has the measurements behind it and the screenshots.

## What does 4DA find?

Advisories that affect the exact versions you have installed, in every project on the machine.

- An advisory counts when the exact version in your lockfile falls inside its affected range.
- Dev-only and transitive copies are labelled. A Rust crate your build never compiles on this host is marked unreachable instead of urgent.
- Malicious-package reports are flagged as "remove or replace", with no version to upgrade to.
- Lockfiles 4DA cannot read yet are listed as not covered, never silently dropped.

Advisories come from a local mirror of OSV, re-synced once it is more than six hours old, so matching keeps working offline. A result is called clear only when that mirror is fresh. When it is not, the answer is "unknown".

## What does it tell you to do?

Each finding is carried through to a command.

- **The fix target.** The smallest release that clears every known advisory on the package, skipping yanked and deprecated releases and any release that pins a still-vulnerable dependency. A new release waits three days before 4DA suggests it, so a compromised publish can be caught and pulled first.
- **The fix path.** For a transitive copy, 4DA reads the lockfile edge or the parent's installed manifest to decide whether a lockfile refresh reaches the fix or which direct dependency has to move, and names the command (`pnpm update --depth Infinity`, `npm update`, `yarn up -R`, `cargo update --precise`). When only semver rules are left to go on, it says so.
- **The Upgrade Plan.** Every fix across your projects in one list, ranked by how many advisories each one clears. Part of Signal.

## Where do you read it?

Three tabs show the same facts.

| Tab | What it answers |
|-----|-----------------|
| **Brief** | "Anything I need to do today?" Computed from your lockfiles, and written by AI if you add a capable model |
| **Preemption** | The worklist, with the Upgrade Plan. Blind Spots and Knowledge Gaps are views inside it |
| **Signal** | What changed in your stack: security fixes and releases for the packages you have |

The morning Brief is prepared at 08:00 local time unless you change it. Notifications can be limited to critical findings and held during quiet hours or while a full-screen app has focus; held notifications are delivered afterwards, never dropped. Closing the window keeps 4DA in the tray. The [Configuration Reference](./CONFIGURATION.md#monitoring) lists these settings.

## How does a coding agent use it?

Through the MCP server, `@4da/mcp-server`. It is free and Apache-2.0, needs no account, and works without the desktop app.

It answers "is this version safe to write?" before an agent edits a manifest, and tells it what an upgrade breaks and which of your files import the package. It has sixteen tools: 11 standalone (`dependency_check`, `upgrade_impact`, `vulnerability_scan`, `upgrade_planner`, `dependency_health`, `what_should_i_know` and more) and 5 that read the desktop app's data.

The install lines are in the [README](../README.md#quick-start). The tool reference is in [4DA-Systems/4da-mcp-server](https://github.com/4DA-Systems/4da-mcp-server#tools).

A command-line tool, `4da`, is a separate download on each release. It reads the desktop app's database: `4da briefing`, `4da signals`, `4da gaps`, `4da health`, `4da status`. Every command takes `--json`.

## What leaves the machine?

4DA has no analytics, no telemetry, no crash reporting and no user accounts, and it runs no server that receives your projects or your results. Your source code and file contents never leave the machine.

- From 1.0.4, advisory matching sends nothing about your dependencies: the OSV archive is downloaded and matched on your machine.
- Release checks send package names, never versions, to the public registries. Settings → Privacy → Registry lookups turns them off, and private package names are never sent.
- A language model is contacted only if you set one up with your own key (Anthropic, OpenAI or any OpenAI-compatible endpoint), or run one locally with Ollama. API keys are kept in the operating system's credential store.

[NETWORK.md](../NETWORK.md) is the complete list of what 4DA contacts, with source references.

## What is optional?

- **A language model.** The dependency engine needs none. A written Brief needs a Sonnet- or GPT-4-class model with your own key, or a ~70B-class local model through Ollama. Without one, the Brief is computed from the facts, with no AI narration.
- **Reading developer news ("interests").** 4DA can also read 16 news and community sources: Hacker News, Lobsters, Reddit, Mastodon, Lemmy, Bluesky, DEV, GitHub, Hugging Face, arXiv, Papers with Code, Stack Overflow, Product Hunt, YouTube, X (with your own API key) and any RSS feed. They are off on a new install and serve the engine; the product is the dependency work above.
- **Other languages.** The interface is available in 13 languages, and titles of fetched items can be translated. The [Multilingual Guide](MULTILINGUAL.md) covers it.

## What is free, and what is Signal?

Free has no account, no card and no expiry. It includes version-confirmed findings for every project on your machine, each with the version that clears it and how the fix lands; the Brief; security fixes in the Signal tab; the MCP server and the CLI.

Signal adds the in-app Upgrade Plan, the full Preemption worklist, releases and breaking changes in the Signal tab, history beyond 30 days, and Blind Spots and Knowledge Gaps. The full lists, the prices and the trial are in the [README](../README.md#pricing).

## For developers

The interface calls the Rust backend through Tauri commands. They are internal and change between releases; the [API Reference](./API_REFERENCE.md) says where they are defined. To build the app yourself, see [Build from source](./BUILD-FROM-SOURCE.md).
