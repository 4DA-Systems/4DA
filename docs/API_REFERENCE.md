# 4DA API Reference

4DA has one supported programmatic interface, the MCP server, and one internal interface, the Tauri
commands its own windows use.

## The MCP server (supported)

`@4da/mcp-server` gives a coding agent or a script 4DA's dependency checks over the Model Context
Protocol: whether a version is safe to write, what an upgrade breaks, which installed versions have
advisories, and what to upgrade first. It runs without the desktop app.

- How to install it: the [README](../README.md).
- Its tools, their inputs and their results are documented next to the code, in
  [4DA-Systems/4da-mcp-server](https://github.com/4DA-Systems/4da-mcp-server).

## Tauri commands (internal)

The interface (React) calls the Rust backend through Tauri commands. They are an internal interface:

- Names, parameters and results change between releases without notice.
- In a release build only the app's own windows can call them (`src-tauri/capabilities/`).
- Nothing outside the app should depend on them.

Where they are defined:

| What | Where |
|------|-------|
| The commands the app registers | the `generate_handler!` list in `src-tauri/src/lib.rs` |
| The typed layer the interface calls them through | `src/lib/commands.ts` |
| Types generated from Rust structs | `src-tauri/bindings/` |

## Why this page is short

Until December 2026 this page listed 40 commands with their signatures. 26 of them did not exist in the
app, and the `Settings` type it showed matched nothing in the code. A hand-kept list of several hundred
internal commands goes stale, so the code above is the reference.
`scripts/check-doc-commands.test.cjs` fails the build when a page under `docs/` shows a call to a command
the app does not register.
