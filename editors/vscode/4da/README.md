# 4DA for VS Code

4DA knows every dependency on your machine and tells you — and your coding agent — what changed and exactly what to run. Privately, locally.

This folder holds an early VS Code extension meant to bring that into the editor: the installed and latest version of a package when you hover its import line, and a squiggle on an import whose installed version has a known advisory.

## Status: early, not published, not ready to use

The extension is not on the VS Code Marketplace or Open VSX, and there is no built download. Treat this folder as source for contributors.

A check on 15 December 2026 (VS Code 1.120 on Windows, `@4da/mcp-server` 6.7.1) found four gaps that stop it showing real data:

1. **The server does not start.** The extension starts the MCP server with VS Code's own executable but does not set `ELECTRON_RUN_AS_NODE`, so the executable opens VS Code instead of running the server.
2. **The server is not pointed at your project.** The extension passes it neither the open folder nor a working directory. On Windows the extension process runs in VS Code's install folder, so that folder is what the server would read.
3. **Advisories are read from the wrong field.** The extension reads `vulnerabilities` from `vulnerability_scan`; the server's default answer lists them under `vulnerable_packages`.
4. **"No known issues" appears when nothing was checked.** A hover prints that line whenever it has no advisories to list, including when the server is not connected. Do not rely on it.

What works today:

- **In your coding agent:** the 4DA MCP server, one command to add. See [4da.ai/mcp](https://4da.ai/mcp/) or the [server's README](https://github.com/4DA-Systems/4da-mcp-server).
- **On your desktop:** the [4DA app](https://4da.ai/download/).

## What it is meant to do

| Surface | What it shows | Where the data comes from |
|---------|---------------|---------------------------|
| Hover on an import line | The package, its installed and latest version, each advisory with its id and severity, and a link to the registry page | The MCP server's `dependency_health` and `vulnerability_scan` tools, which need no desktop app |
| Squiggle on an import line | One entry per advisory: critical as an error, high and medium as a warning, low as information. Only the first 100 lines of the open file are read | The same two tools |
| Status bar item and sidebar panel | A count and a list of the desktop app's signals, with a shield icon when one is a security alert or a breaking change | `get_actionable_signals`, which reads the 4DA desktop app's data, so there is nothing to show without the app |

Import lines are recognised in TypeScript and JavaScript (`import`, `from`, and `require()` for hovers), Python (`import`, `from`), Rust (`use name::`) and, for hovers only, Go. The name on the import line is taken as the package name, so a Python package whose import name differs from its PyPI name is not matched.

## Build it

```bash
cd editors/vscode/4da
npm ci
npm run compile        # TypeScript to dist/
npx vsce package       # writes 4da-0.1.0.vsix
```

To load it from source without packaging, start VS Code with `--extensionDevelopmentPath` set to this folder.

The extension looks for the MCP server's `dist/index.js` in this order and uses the first one that exists:

1. `4da.mcpServerPath` in your user settings (a path ending in `.js`; workspace settings are ignored)
2. The `FOURDA_MCP_SERVER` environment variable
3. A global npm install (`npm install -g @4da/mcp-server`) in npm's default global folder
4. `4da/mcp-server` under the app data folder
5. A checkout of [4da-mcp-server](https://github.com/4DA-Systems/4da-mcp-server) next to this repository

Running the server with `npx`, as the main README does, does not put it in any of these places.

## Settings

| Setting | Description | Default |
|---------|-------------|---------|
| `4da.showStatusBar` | Declared, but not read yet: the status bar item is always shown | `true` |
| `4da.refreshInterval` | Seconds between refreshes (read when the extension starts) | `300` |
| `4da.mcpServerPath` | Path to the MCP server's `dist/index.js` (user settings only) | Found automatically |

## Commands

| Command | Description |
|---------|-------------|
| `4DA: Show Signals` | Open the signal panel |
| `4DA: Refresh Signals` | Refresh the status bar, the panel and the squiggles |
| `4DA: Open Desktop App` | Open the 4DA desktop app |

## Privacy

The extension makes no network requests of its own and has no telemetry. It talks to the MCP server it starts on your machine, over that process's standard input and output.

The MCP server does use the network: to check your dependencies it sends public package names and versions to OSV.dev and the package registries, and it reads changelogs from GitHub. It does not send source code, and it does not look up packages it recognises as private. "How It Works" in the [server's README](https://github.com/4DA-Systems/4da-mcp-server#how-it-works) says what is sent, and when.

## Links

- [4DA](https://4da.ai): the desktop app
- [@4da/mcp-server](https://www.npmjs.com/package/@4da/mcp-server): the MCP server, for Claude Code, Cursor, Windsurf and other agents
- [Source](https://github.com/4DA-Systems/4DA)

## License

Functional Source License 1.1, Apache 2.0 Future License (FSL-1.1-Apache-2.0)

Copyright 2026 4DA Systems Pty Ltd
