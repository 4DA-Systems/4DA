# Getting Started with 4DA

4DA knows every dependency on your machine and tells you — and your coding agent — what changed and exactly what to run. Privately, locally.

No account and no card are needed. Install the app, point it at the folders that hold your projects, and read the Brief.

## 1. Install

### From a pre-built release (recommended)

Download the latest installer for your platform from the [Releases page](https://github.com/4DA-Systems/4DA/releases/latest).

- **Windows** — `.exe` installer. The installer is not yet code-signed, so Windows SmartScreen shows "Unknown publisher" on first run; verify the SHA-256 against `SHASUMS256.txt`, then click **More info → Run anyway**. See the full [Windows install guide](launch/WINDOWS-INSTALL.md) for SHA-256 verification, signature validation, and auto-update details.
- **macOS** — `.dmg` disk image. Drag 4DA to Applications. Builds are signed and notarised by Apple.
- **Linux** — `.AppImage` (portable), `.deb` (Debian/Ubuntu), or `.rpm` (Fedora/RHEL).

Every release publishes SHA-256 checksums and a minisign signature. On Windows, where builds are not yet code-signed, verify before running.

### From source

See [Build from source](./BUILD-FROM-SOURCE.md).

## 2. Tell 4DA where your projects are

On first launch 4DA asks how it should learn your stack: scan your project folders (the scan stays on this device), set it up by hand, or start with defaults. You can add or remove folders later in Settings.

4DA reads the lockfiles in those folders: `Cargo.lock`, `package-lock.json`, `npm-shrinkwrap.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `poetry.lock`, `uv.lock`, `pdm.lock`, `Pipfile.lock`, `requirements*.txt` and `go.mod`/`go.sum`, plus early `Gemfile.lock` and `composer.lock`. Formats it cannot read yet are listed as not covered.

## 3. Read the Brief

The Brief answers "anything I need to do today?": each advisory that affects a version you have installed, the version that clears it, and the command to run. Preemption holds the full worklist. Signal shows what changed in your stack.

Nothing more is required. The dependency engine needs no API key and no model.

## Optional: a language model

With a capable model, the Brief is written by AI; without one, it is computed from the facts, with no AI narration. Use your own key (Anthropic, OpenAI or any OpenAI-compatible endpoint) or a local model through Ollama, and set it up in Settings. A written Brief needs a Sonnet- or GPT-4-class model, or a ~70B-class local model.

[NETWORK.md](../NETWORK.md) lists what a model is sent. Keys are kept in the operating system's credential store, not in the settings file.

## Optional: developer news ("interests")

4DA can also read news and community sources and score their items against your projects. They are off on a new install; turn on the ones you want in Settings.

## Optional: your coding agent

The MCP server gives a coding agent the same dependency checks, with or without the desktop app. The install lines are in the [README](../README.md#quick-start).

## Next steps

- [Features Guide](./FEATURES.md): what the app does
- [Configuration Reference](./CONFIGURATION.md): every setting, and where the settings file is
- [Setup Guide](./SETUP-GUIDE.md): troubleshooting
- [NETWORK.md](../NETWORK.md): everything 4DA contacts
- [API Reference](./API_REFERENCE.md): for developers
