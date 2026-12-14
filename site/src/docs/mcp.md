---
layout: docs.njk
eyebrow: "Integrate"
title: "MCP server & agents — 4DA Docs"
description: "Plug 4DA into Claude Code, Cursor, Windsurf, or any MCP client with one command. 16 tools, 11 standalone."
permalink: "/docs/mcp/"
templateEngineOverride: md
---

# MCP server & agents

The fastest way to try 4DA is to plug it into the AI tools you already use. For Claude Code it is one command:

```bash
claude mcp add --scope user 4da -- npx -y --prefer-offline @4da/mcp-server@6.7.1
```

Run the server once in a terminal first: `npx -y @4da/mcp-server@6.7.1 --version` should print the version. The first run downloads the package, and an editor gives a server a fixed time to start (Claude Code 30 seconds); a download the editor ends part-way can leave npx with a half-unpacked copy that fails every later start. If that happened, delete the `_npx` folder inside the folder `npm config get cache` prints and start again.

The server scans the project your editor has open, detects your stack, and gives your assistant live vulnerability scanning, dependency health, upgrade planning, and ecosystem intelligence. No API keys. No accounts. Works standalone — no desktop app required.

Requires **Node.js 22.13 or newer**: it uses Node's built-in SQLite, so installing it compiles nothing and runs no install script. On an older Node.js the server stops at start-up with one line that says so.

## Connect your client

Point any MCP-compatible client — Claude Code, Cursor, Windsurf, VS Code (Copilot) — at the server. A typical config:

```json
{
  "mcpServers": {
    "4da": {
      "command": "npx",
      "args": ["-y", "--prefer-offline", "@4da/mcp-server@6.7.1"]
    }
  }
}
```

The version is pinned, so what runs changes only when you change it, and `--prefer-offline` starts a cached version without asking the registry first. The server tells your agent when a newer release is published. To write this entry into Cursor, VS Code, Windsurf, Devin and Claude Desktop for you, run `npx -y @4da/mcp-server@latest --setup`.

## The 16 tools

**11 tools work standalone**, with zero setup — upgrade impact (what changes between your version and the next, and which of your files it touches), pre-install dependency checks, vulnerability scanning, dependency health, upgrade planning, ecosystem news, pre-task briefings, project context, decision memory, alignment checking against your past decisions, and cross-session agent memory.

**5 more read the desktop app's data**, so they need the app installed: the news items the app scored as relevant, its actionable signals, knowledge gaps (dependencies with advisories or releases you have not looked at), saving or dismissing an item (recorded in the app's own feedback tables), and Developer DNA (your primary stack and top dependencies).

Every tool reliably returns useful data; none are stubs. The standalone tools mean an agent gets real value the moment it connects, before you've installed anything else.

## Why an agent wants this

- **Security in the loop** — the agent can check *your* dependencies against CVE/OSV before it suggests an upgrade.
- **Persistent memory** — decisions and context carry across sessions and across tools, so the agent doesn't relearn your project every morning.
- **Pre-task briefs** — tailored startup context for whatever you're about to work on.

Next: **[CLI](/docs/cli/)**.
