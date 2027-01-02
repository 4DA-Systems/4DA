#!/usr/bin/env node
/**
 * generate-knowledge.cjs
 *
 * Scans the 4DA codebase and generates always-current knowledge manifests
 * that expert agents read at startup instead of relying on baked-in knowledge.
 *
 * Output: .claude/knowledge/*.md (7 manifests)
 *
 * Usage:  node scripts/generate-knowledge.cjs
 * Auto:   Runs at session start via hook
 */

const fs = require("fs");
const path = require("path");
const { execSync } = require("child_process");

const ROOT = path.resolve(__dirname, "..");
const KNOWLEDGE_DIR = path.join(ROOT, ".claude", "knowledge");
const RUST_SRC = path.join(ROOT, "src-tauri", "src");
const REACT_SRC = path.join(ROOT, "src");
const LIB_RS = path.join(RUST_SRC, "lib.rs");
const COMMANDS_TS = path.join(REACT_SRC, "lib", "commands.ts");

// Ensure output dir
if (!fs.existsSync(KNOWLEDGE_DIR)) {
  fs.mkdirSync(KNOWLEDGE_DIR, { recursive: true });
}

const TIMESTAMP = new Date().toISOString().replace("T", " ").slice(0, 19);

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

function walkDir(dir, extensions) {
  const results = [];
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return results;
  }
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (["target", "node_modules", ".git", "dist"].includes(entry.name))
        continue;
      results.push(...walkDir(full, extensions));
    } else if (entry.isFile()) {
      const ext = path.extname(entry.name);
      if (extensions.includes(ext)) {
        results.push(full);
      }
    }
  }
  return results;
}

function lineCount(filepath) {
  try {
    return fs.readFileSync(filepath, "utf-8").split("\n").length;
  } catch {
    return 0;
  }
}

function relPath(filepath) {
  return path.relative(ROOT, filepath).replace(/\\/g, "/");
}

function safeExec(cmd) {
  try {
    return execSync(cmd, { cwd: ROOT, encoding: "utf-8", timeout: 10000 });
  } catch {
    return "";
  }
}

function grepFiles(dir, extensions, regex) {
  const results = [];
  for (const file of walkDir(dir, extensions)) {
    const content = fs.readFileSync(file, "utf-8");
    const lines = content.split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (regex.test(lines[i])) {
        results.push({ file: relPath(file), line: i + 1, text: lines[i].trim() });
      }
    }
  }
  return results;
}

function getDirectoryModules(dir) {
  const modules = {};
  try {
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
      if (entry.isDirectory() && !["target", "bin"].includes(entry.name)) {
        const modDir = path.join(dir, entry.name);
        const files = walkDir(modDir, [".rs"]);
        const totalLines = files.reduce((sum, f) => sum + lineCount(f), 0);
        modules[entry.name] = {
          files: files.map((f) => relPath(f)),
          fileCount: files.length,
          totalLines,
        };
      }
    }
  } catch {}
  return modules;
}

function getRecentGitLog(pathFilter, count = 10) {
  // Use forward slashes for git on Windows
  const normalized = pathFilter.replace(/\\/g, "/");
  return safeExec(
    `git log --oneline -${count} -- "${normalized}"`
  ).trim();
}

function getLastModified(pathFilter) {
  const normalized = pathFilter.replace(/\\/g, "/");
  const result = safeExec(
    `git log -1 --format="%ar" -- "${normalized}"`
  ).trim();
  return result || "unknown";
}

// ---------------------------------------------------------------------------
// IPC Contract Parsers (from validate-commands.cjs)
// ---------------------------------------------------------------------------

function parseRustCommands() {
  const rustFiles = walkDir(RUST_SRC, [".rs"]);
  const commands = new Map(); // name -> first file found (deduplicates #[cfg]-gated variants)

  for (const file of rustFiles) {
    const content = fs.readFileSync(file, "utf-8");
    const lines = content.split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].trim().includes("#[tauri::command]")) {
        for (let j = i + 1; j < Math.min(i + 10, lines.length); j++) {
          const fnMatch = lines[j].match(
            /^\s*(?:pub\s+)?(?:async\s+)?fn\s+([a-z_][a-z0-9_]*)/
          );
          if (fnMatch) {
            // For #[cfg]-gated duplicates, prefer the non-lib.rs definition
            // (lib.rs contains stubs; the real implementation is elsewhere)
            const name = fnMatch[1];
            const filePath = relPath(file);
            if (!commands.has(name) || filePath !== "src-tauri/src/lib.rs") {
              commands.set(name, filePath);
            }
            break;
          }
        }
      }
    }
  }
  return commands;
}

function parseRegisteredCommands() {
  const content = fs.readFileSync(LIB_RS, "utf-8");
  const registered = new Map(); // name -> module path

  const handlerMatch = content.match(/generate_handler!\s*\[([\s\S]*?)\]/);
  if (!handlerMatch) return registered;

  for (const line of handlerMatch[1].split("\n")) {
    const stripped = line.replace(/\/\/.*$/, "");
    for (const entry of stripped.split(",")) {
      const trimmed = entry.trim();
      if (trimmed && trimmed.includes("::")) {
        const parts = trimmed.split("::");
        const fnName = parts[parts.length - 1].trim();
        if (fnName && /^[a-z_][a-z0-9_]*$/.test(fnName)) {
          registered.set(fnName, parts.slice(0, -1).join("::"));
        }
      }
    }
  }
  return registered;
}

function parseTsCommandFunctions() {
  if (!fs.existsSync(COMMANDS_TS)) return new Set();
  const content = fs.readFileSync(COMMANDS_TS, "utf-8");
  const commands = new Set();
  const lines = content.split("\n");

  // Find the CommandMap interface and extract ONLY its top-level keys.
  // Keys follow the pattern:  command_name: { params: ...; result: ... };
  // Some entries span multiple lines (multi-line params object).
  // We match at brace depth 1 (before processing current line's braces).
  let inCommandMap = false;
  let braceDepth = 0;

  for (const line of lines) {
    // Detect start of CommandMap interface
    if (/interface\s+CommandMap\s*\{/.test(line)) {
      inCommandMap = true;
      braceDepth = 1;
      continue;
    }

    if (!inCommandMap) continue;

    // Save depth BEFORE processing this line's braces
    const depthBeforeLine = braceDepth;

    // Track brace depth
    for (const ch of line) {
      if (ch === "{") braceDepth++;
      else if (ch === "}") braceDepth--;
    }

    // braceDepth 0 means we've closed CommandMap
    if (braceDepth <= 0) {
      inCommandMap = false;
      continue;
    }

    // Match top-level keys: at depth 1 BEFORE this line's braces are counted,
    // the pattern is: command_name: { (the opening brace of the value object)
    if (depthBeforeLine === 1) {
      const keyMatch = line.match(/^\s+([a-z_][a-z0-9_]*)\s*:\s*\{/);
      if (keyMatch) {
        commands.add(keyMatch[1]);
      }
    }
  }

  return commands;
}

function findRawInvokes() {
  const tsFiles = walkDir(REACT_SRC, [".ts", ".tsx"]);
  const cmdNorm = path.normalize(COMMANDS_TS);
  const rawInvokes = [];

  for (const file of tsFiles) {
    if (path.normalize(file) === cmdNorm) continue;
    const content = fs.readFileSync(file, "utf-8");
    const lines = content.split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (/\binvoke\s*[<(]/.test(lines[i])) {
        rawInvokes.push({
          file: relPath(file),
          line: i + 1,
          text: lines[i].trim(),
        });
      }
    }
  }
  return rawInvokes;
}

// ---------------------------------------------------------------------------
// GENERATOR 1: Topology (for Chief router)
// ---------------------------------------------------------------------------

function generateTopology() {
  const rustFiles = walkDir(RUST_SRC, [".rs"]);
  const tsFiles = walkDir(REACT_SRC, [".ts", ".tsx"]);
  const rustModules = getDirectoryModules(RUST_SRC);
  const registered = parseRegisteredCommands();

  // Count top-level Rust files (not in subdirectories)
  const topLevelRust = rustFiles.filter((f) => {
    const rel = path.relative(RUST_SRC, f);
    return !rel.includes(path.sep);
  });

  // Count component directories
  const componentDir = path.join(REACT_SRC, "components");
  const componentDirs = {};
  try {
    const entries = fs.readdirSync(componentDir, { withFileTypes: true });
    for (const e of entries) {
      if (e.isDirectory()) {
        const files = walkDir(path.join(componentDir, e.name), [".ts", ".tsx"]);
        componentDirs[e.name] = files.length;
      }
    }
  } catch {}

  // Group registered commands by module
  const commandsByModule = {};
  for (const [cmd, mod] of registered) {
    const key = mod.split("::")[0];
    if (!commandsByModule[key]) commandsByModule[key] = [];
    commandsByModule[key].push(cmd);
  }

  let md = `# 4DA System Topology
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## Scale
| Metric | Count |
|--------|-------|
| Rust files | ${rustFiles.length} |
| TypeScript files | ${tsFiles.length} |
| Registered IPC commands | ${registered.size} |
| Rust modules (directories) | ${Object.keys(rustModules).length} |
| Frontend component groups | ${Object.keys(componentDirs).length} |

## Rust Module Map
| Module | Files | Lines | Last Modified | Domain |
|--------|-------|-------|---------------|--------|
`;

  const domainMap = {
    ace: "Context Engine",
    autophagy: "Content Metabolism",
    db: "Data Layer",
    scoring: "Scoring & ML",
    settings: "Settings",
    sources: "Content Sources",
    source_fetching: "Source Fetching",
    extractors: "File Extractors",
    plugins: "Plugin System",
    query: "Query Engine",
    content_personalization: "Content Personalization",
    decision_advantage: "Decision Intelligence",
    stacks: "Stack Intelligence",
    suns: "Background Jobs",
    taste_test: "Taste Test Calibration",
    void_engine: "Void Engine",
  };

  for (const [mod, data] of Object.entries(rustModules).sort()) {
    const domain = domainMap[mod] || mod;
    const lastMod = getLastModified(`src-tauri/src/${mod}/`);
    md += `| \`${mod}/\` | ${data.fileCount} | ${data.totalLines} | ${lastMod} | ${domain} |\n`;
  }

  const topLevelLastMod = getLastModified("src-tauri/src/*.rs");
  md += `| _(top-level .rs)_ | ${topLevelRust.length} | ${topLevelRust.reduce((s, f) => s + lineCount(f), 0)} | ${topLevelLastMod} | Commands & Core |\n`;

  md += `\n## IPC Commands by Domain\n`;
  for (const [mod, cmds] of Object.entries(commandsByModule).sort()) {
    md += `- **${mod}** (${cmds.length}): ${cmds.slice(0, 5).join(", ")}${cmds.length > 5 ? ` ... +${cmds.length - 5} more` : ""}\n`;
  }

  md += `\n## Frontend Component Groups\n| Group | Files | Last Modified |\n|-------|-------|---------------|\n`;
  for (const [dir, count] of Object.entries(componentDirs).sort()) {
    const lastMod = getLastModified(`src/components/${dir}/`);
    md += `| \`${dir}/\` | ${count} | ${lastMod} |\n`;
  }

  md += `\n## Domain → Expert Routing\n`;
  md += `| Issue Area | Primary Expert | Backup Expert |\n`;
  md += `|------------|---------------|---------------|\n`;
  md += `| Rust compilation, lifetimes, async | Rust Systems | — |\n`;
  md += `| React components, hooks, state | React UI | — |\n`;
  md += `| SQLite, migrations, sqlite-vec | Data Layer | Rust Systems |\n`;
  md += `| IPC commands, invoke, serialization | IPC Bridge | Rust Systems + React UI |\n`;
  md += `| PASIFA scoring, embeddings, relevance | Scoring & ML | Data Layer |\n`;
  md += `| Security, privacy, invariants | Security | All |\n`;
  md += `| Source fetching, API failures | Rust Systems | IPC Bridge |\n`;
  md += `| UI layout, design system, a11y | React UI | — |\n`;
  md += `| Performance, memory, latency | Rust Systems | React UI |\n`;

  return md;
}

// ---------------------------------------------------------------------------
// GENERATOR 2: Rust Systems
// ---------------------------------------------------------------------------

function generateRustSystems() {
  const modules = getDirectoryModules(RUST_SRC);
  const allRustFiles = walkDir(RUST_SRC, [".rs"]);

  // Extract key public items
  const traits = grepFiles(RUST_SRC, [".rs"], /^\s*pub\s+(?:async\s+)?trait\s+/);
  const structs = grepFiles(RUST_SRC, [".rs"], /^\s*pub\s+struct\s+/);
  const enums = grepFiles(RUST_SRC, [".rs"], /^\s*pub\s+enum\s+/);
  const errorTypes = grepFiles(RUST_SRC, [".rs"], /derive.*thiserror|#\[error\(/);

  // Top-level files with sizes (the command files)
  const topLevel = allRustFiles
    .filter((f) => !path.relative(RUST_SRC, f).includes(path.sep))
    .map((f) => ({
      name: path.basename(f),
      lines: lineCount(f),
      rel: relPath(f),
    }))
    .sort((a, b) => b.lines - a.lines);

  const recentGit = getRecentGitLog("src-tauri/src/");

  // Cargo dependencies
  let deps = [];
  try {
    const cargo = fs.readFileSync(
      path.join(ROOT, "src-tauri", "Cargo.toml"),
      "utf-8"
    );
    const depMatch = cargo.match(/\[dependencies\]([\s\S]*?)(?:\n\[|\n*$)/);
    if (depMatch) {
      deps = depMatch[1]
        .split("\n")
        .filter((l) => l.match(/^[a-z]/))
        .map((l) => l.split("=")[0].trim())
        .slice(0, 40);
    }
  } catch {}

  let md = `# Rust Systems Knowledge
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## Module Inventory
| Module | Files | Total Lines | Purpose |
|--------|-------|-------------|---------|
`;

  for (const [mod, data] of Object.entries(modules).sort()) {
    md += `| \`${mod}/\` | ${data.fileCount} | ${data.totalLines} | |\n`;
  }

  md += `\n## Top-Level Files (by size)\n| File | Lines |\n|------|-------|\n`;
  for (const f of topLevel.slice(0, 30)) {
    md += `| \`${f.name}\` | ${f.lines} |\n`;
  }

  md += `\n## Key Traits (${traits.length})\n`;
  for (const t of traits.slice(0, 20)) {
    md += `- \`${t.file}:${t.line}\` — ${t.text.replace(/^\s*pub\s+/, "")}\n`;
  }

  md += `\n## Key Structs (${structs.length} total, showing top 30)\n`;
  for (const s of structs.slice(0, 30)) {
    const name = s.text.match(/struct\s+(\w+)/)?.[1] || s.text;
    md += `- \`${s.file}:${s.line}\` — ${name}\n`;
  }

  md += `\n## Error Types (${errorTypes.length})\n`;
  for (const e of errorTypes.slice(0, 15)) {
    md += `- \`${e.file}:${e.line}\` — ${e.text}\n`;
  }

  md += `\n## Key Dependencies\n${deps.map((d) => `- ${d}`).join("\n")}\n`;

  md += `\n## Critical Patterns\n`;
  md += `- **MutexGuard across await:** \`MutexGuard<SourceRegistry>\` is NOT Send. Never hold across .await.\n`;
  md += `- **Error handling:** Use \`thiserror\` for types, \`anyhow\` for app errors. ResultExt in \`error.rs\` for .context()/.with_context().\n`;
  md += `- **No unwrap/panic:** Use graceful fallbacks in production code.\n`;
  md += `- **sqlite-vec KNN:** Use \`k = ?\` in WHERE, NOT \`LIMIT\` at end.\n`;

  md += `\n## Recent Changes\n\`\`\`\n${recentGit || "(no recent changes)"}\n\`\`\`\n`;

  return md;
}

// ---------------------------------------------------------------------------
// GENERATOR 3: React UI
// ---------------------------------------------------------------------------

function generateReactUI() {
  const componentDir = path.join(REACT_SRC, "components");
  const hooksDir = path.join(REACT_SRC, "hooks");
  const storeDir = path.join(REACT_SRC, "store");
  const typesDir = path.join(REACT_SRC, "types");
  const localesDir = path.join(REACT_SRC, "locales");

  // Components
  const componentGroups = {};
  const topLevelComponents = [];
  try {
    const entries = fs.readdirSync(componentDir, { withFileTypes: true });
    for (const e of entries) {
      const full = path.join(componentDir, e.name);
      if (e.isDirectory()) {
        const files = walkDir(full, [".tsx", ".ts"]).map((f) => ({
          name: path.basename(f),
          lines: lineCount(f),
        }));
        componentGroups[e.name] = files;
      } else if (e.name.endsWith(".tsx") || e.name.endsWith(".ts")) {
        topLevelComponents.push({
          name: e.name,
          lines: lineCount(full),
        });
      }
    }
  } catch {}

  // Hooks
  const hooks = walkDir(hooksDir, [".ts", ".tsx"])
    .filter((f) => !f.includes("__tests__"))
    .map((f) => ({
      name: path.basename(f),
      lines: lineCount(f),
    }));

  // Store
  const storeFiles = walkDir(storeDir, [".ts"])
    .filter((f) => !f.includes("__tests__"))
    .map((f) => ({
      name: path.basename(f),
      lines: lineCount(f),
    }));

  // Types
  const typeFiles = walkDir(typesDir, [".ts"]).map((f) => ({
    name: path.basename(f),
    lines: lineCount(f),
  }));

  // i18n coverage
  const locales = [];
  try {
    const entries = fs.readdirSync(localesDir, { withFileTypes: true });
    for (const e of entries) {
      if (e.isDirectory()) {
        const files = walkDir(path.join(localesDir, e.name), [".json"]);
        locales.push({ locale: e.name, fileCount: files.length });
      }
    }
  } catch {}

  const recentGit = getRecentGitLog("src/");

  let md = `# React UI Knowledge
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## Component Groups
| Group | Files | Largest File |
|-------|-------|-------------|
`;

  for (const [group, files] of Object.entries(componentGroups).sort()) {
    const largest = files.sort((a, b) => b.lines - a.lines)[0];
    md += `| \`${group}/\` | ${files.length} | ${largest ? `${largest.name} (${largest.lines}L)` : "—"} |\n`;
  }

  md += `\n## Top-Level Components (${topLevelComponents.length})\n`;
  const topSorted = topLevelComponents.sort((a, b) => b.lines - a.lines);
  for (const c of topSorted.slice(0, 20)) {
    md += `- \`${c.name}\` (${c.lines}L)\n`;
  }

  md += `\n## Hooks (${hooks.length})\n`;
  for (const h of hooks) {
    md += `- \`${h.name}\` (${h.lines}L)\n`;
  }

  md += `\n## Store (${storeFiles.length})\n`;
  for (const s of storeFiles) {
    md += `- \`${s.name}\` (${s.lines}L)\n`;
  }

  md += `\n## Types (${typeFiles.length})\n`;
  for (const t of typeFiles) {
    md += `- \`${t.name}\` (${t.lines}L)\n`;
  }

  md += `\n## i18n Coverage\n| Locale | Files |\n|--------|-------|\n`;
  for (const l of locales) {
    md += `| ${l.locale} | ${l.fileCount} |\n`;
  }

  md += `\n## Design System Tokens\n`;
  md += `- Background: #0A0A0A / #141414 / #1F1F1F\n`;
  md += `- Text: #FFFFFF / #A0A0A0 / #8A8A8A\n`;
  md += `- Accent: #FFFFFF / #D4AF37 / #2A2A2A\n`;
  md += `- Fonts: Inter (UI), JetBrains Mono (code)\n`;

  md += `\n## Critical Patterns\n`;
  md += `- All IPC calls go through \`src/lib/commands.ts\` — never raw \`invoke()\`\n`;
  md += `- Error boundaries required for all component trees\n`;
  md += `- i18n: all user-facing strings via \`useTranslation()\`\n`;
  md += `- File limits: .tsx warn at 300L, error at 450L\n`;

  md += `\n## Recent Changes\n\`\`\`\n${recentGit || "(no recent changes)"}\n\`\`\`\n`;

  return md;
}

// ---------------------------------------------------------------------------
// GENERATOR 4: IPC Contracts (the crown jewel)
// ---------------------------------------------------------------------------

function generateIPCContracts() {
  const rustCommands = parseRustCommands();
  const registered = parseRegisteredCommands();
  const tsFunctions = parseTsCommandFunctions();
  const rawInvokes = findRawInvokes();

  // Cross-reference analysis
  const registeredNotTs = [...registered.keys()]
    .filter((c) => !tsFunctions.has(c))
    .sort();
  const tsNotRegistered = [...tsFunctions]
    .filter((c) => !registered.has(c))
    .sort();
  const definedNotRegistered = [...rustCommands.keys()]
    .filter((c) => !registered.has(c))
    .sort();
  const healthy = [...registered.keys()]
    .filter((c) => tsFunctions.has(c))
    .sort();

  const issueCount =
    registeredNotTs.length + tsNotRegistered.length;

  // Explain the definition vs registration gap if it exists
  const defGap = registered.size - rustCommands.size;
  const gapNote = defGap > 0
    ? `\n> **Note:** Definitions (${rustCommands.size}) < registrations (${registered.size}) because ${defGap} commands have \`#[cfg]\`-gated duplicate definitions (feature-gated stubs in lib.rs + real implementations elsewhere). The scanner deduplicates but counts unique names. This is expected.\n`
    : "";

  let md = `# IPC Contract Map
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## Health Summary
| Metric | Count | Status |
|--------|-------|--------|
| Rust \`#[tauri::command]\` definitions | ${rustCommands.size} | — |
| \`generate_handler![]\` registrations | ${registered.size} | — |
| \`commands.ts\` typed functions | ${tsFunctions.size} | — |
| Raw \`invoke()\` bypasses | ${rawInvokes.length} | ${rawInvokes.length > 10 ? "WARNING" : "OK"} |
| Healthy (registered + typed) | ${healthy.length} | — |
| **Contract issues** | **${issueCount}** | **${issueCount === 0 ? "CLEAN" : "NEEDS ATTENTION"}** |
${gapNote}
`;

  if (registeredNotTs.length > 0) {
    md += `## GHOST RISK: Registered but NO TypeScript Binding (${registeredNotTs.length})\nThese commands are registered in Rust but have no typed function in commands.ts.\nFrontend code calling these will silently fail.\n`;
    for (const cmd of registeredNotTs) {
      md += `- \`${cmd}\` (module: ${registered.get(cmd)})\n`;
    }
    md += `\n`;
  }

  if (tsNotRegistered.length > 0) {
    md += `## DEAD CODE: In commands.ts but NOT Registered (${tsNotRegistered.length})\nThese TypeScript functions have no registered Rust handler — calls will always fail.\n`;
    for (const cmd of tsNotRegistered) {
      md += `- \`${cmd}\`\n`;
    }
    md += `\n`;
  }

  if (definedNotRegistered.length > 0) {
    md += `## INFO: Rust #[tauri::command] but NOT Registered (${definedNotRegistered.length})\nThese functions have the command attribute but are intentionally not in generate_handler![]. Not a contract issue.\n`;
    for (const cmd of definedNotRegistered) {
      md += `- \`${cmd}\` in \`${rustCommands.get(cmd)}\`\n`;
    }
    md += `\n`;
  }

  if (rawInvokes.length > 0) {
    md += `## Raw invoke() Calls Bypassing Typed Layer (${rawInvokes.length})\n`;
    // Group by file
    const byFile = {};
    for (const inv of rawInvokes) {
      if (!byFile[inv.file]) byFile[inv.file] = [];
      byFile[inv.file].push(inv);
    }
    for (const [file, invs] of Object.entries(byFile)) {
      md += `### \`${file}\`\n`;
      for (const inv of invs) {
        md += `- L${inv.line}: \`${inv.text.slice(0, 100)}\`\n`;
      }
    }
    md += `\n`;
  }

  md += `## Full Command Registry (${registered.size})\n`;
  md += `| Command | Rust Module | In commands.ts |\n`;
  md += `|---------|-------------|---------------|\n`;

  const allCmds = [...registered.keys()].sort();
  for (const cmd of allCmds) {
    const inTs = tsFunctions.has(cmd) ? "yes" : "**NO**";
    md += `| \`${cmd}\` | ${registered.get(cmd)} | ${inTs} |\n`;
  }

  return md;
}

// ---------------------------------------------------------------------------
// GENERATOR 5: Data Layer
// ---------------------------------------------------------------------------

function generateDataLayer() {
  const dbDir = path.join(RUST_SRC, "db");
  const dbFiles = walkDir(dbDir, [".rs"]).map((f) => ({
    name: path.basename(f),
    lines: lineCount(f),
    rel: relPath(f),
  }));

  // Schema patterns — extract just table names, not full lines
  const createTables = grepFiles(RUST_SRC, [".rs"], /CREATE\s+TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(\w+)/i);
  const alterTables = grepFiles(RUST_SRC, [".rs"], /ALTER\s+TABLE\s+(\w+)/i);

  // Deduplicate table names (same table created in multiple places = migrations)
  const tableNames = new Set();
  for (const ct of createTables) {
    const nameMatch = ct.text.match(/CREATE\s+TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(\w+)/i);
    if (nameMatch) tableNames.add(nameMatch[1]);
  }

  // Transaction usage — count per file, not list every call site
  const transactions = grepFiles(RUST_SRC, [".rs"], /\.transaction\s*\(|Transaction::new|begin_transaction/);
  const txByFile = {};
  for (const t of transactions) {
    if (!txByFile[t.file]) txByFile[t.file] = 0;
    txByFile[t.file]++;
  }

  // sqlite-vec patterns — count per file
  const vecQueries = grepFiles(RUST_SRC, [".rs"], /vec_search|sqlite_vec|embedding.*distance|knn|vec0/i);
  const vecByFile = {};
  for (const v of vecQueries) {
    if (!vecByFile[v.file]) vecByFile[v.file] = 0;
    vecByFile[v.file]++;
  }

  const kPatterns = grepFiles(RUST_SRC, [".rs"], /k\s*=\s*\?/);

  const recentGit = getRecentGitLog("src-tauri/src/db/");

  let md = `# Data Layer Knowledge
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## DB Module Files
| File | Lines |
|------|-------|
`;

  for (const f of dbFiles.sort((a, b) => b.lines - a.lines)) {
    md += `| \`${f.name}\` | ${f.lines} |\n`;
  }

  md += `\n## Tables (${tableNames.size} unique)\n`;
  md += [...tableNames].sort().map((t) => `- \`${t}\``).join("\n") + "\n";

  md += `\n## Schema Locations (${createTables.length} CREATE + ${alterTables.length} ALTER)\n`;
  // Group by file, show count not every line
  const schemaByFile = {};
  for (const ct of [...createTables, ...alterTables]) {
    if (!schemaByFile[ct.file]) schemaByFile[ct.file] = 0;
    schemaByFile[ct.file]++;
  }
  for (const [file, count] of Object.entries(schemaByFile).sort((a, b) => b[1] - a[1])) {
    md += `- \`${file}\` — ${count} schema statements\n`;
  }

  md += `\n## Transaction Coverage (${transactions.length} call sites across ${Object.keys(txByFile).length} files)\n`;
  for (const [file, count] of Object.entries(txByFile).sort((a, b) => b[1] - a[1]).slice(0, 10)) {
    md += `- \`${file}\` — ${count} transactions\n`;
  }

  md += `\n## sqlite-vec Usage (${vecQueries.length} references across ${Object.keys(vecByFile).length} files)\n`;
  for (const [file, count] of Object.entries(vecByFile).sort((a, b) => b[1] - a[1])) {
    md += `- \`${file}\` — ${count} references\n`;
  }

  md += `\n## KNN k= Pattern (${kPatterns.length} correct usages)\n`;
  for (const k of kPatterns.slice(0, 5)) {
    md += `- \`${k.file}:${k.line}\`\n`;
  }

  md += `\n## Critical Gotchas\n`;
  md += `- **sqlite-vec KNN:** \`k = ?\` goes in WHERE clause, NOT \`LIMIT\` at end\n`;
  md += `- **All DB writes** must be wrapped in transactions\n`;
  md += `- **Schema changes** require migration entries in \`db/migrations.rs\`\n`;
  md += `- **Embedding dimensions** must match across system (check embeddings.rs)\n`;

  md += `\n## Recent Changes\n\`\`\`\n${recentGit || "(no recent changes)"}\n\`\`\`\n`;

  return md;
}

// ---------------------------------------------------------------------------
// GENERATOR 6: Scoring & ML
// ---------------------------------------------------------------------------

function generateScoringML() {
  const scoringDir = path.join(RUST_SRC, "scoring");
  const scoringFiles = walkDir(scoringDir, [".rs"]).map((f) => ({
    name: path.basename(f),
    lines: lineCount(f),
    rel: relPath(f),
  }));

  // ACE files
  const aceDir = path.join(RUST_SRC, "ace");
  const aceFiles = walkDir(aceDir, [".rs"]).map((f) => ({
    name: path.basename(f),
    lines: lineCount(f),
    rel: relPath(f),
  }));

  // Embedding references
  const embeddingFile = path.join(RUST_SRC, "embeddings.rs");
  const embeddingLines = lineCount(embeddingFile);

  // Scoring-related patterns
  const scoreCalcs = grepFiles(scoringDir, [".rs"], /fn\s+(?:calculate|compute|score)/);
  const thresholds = grepFiles(RUST_SRC, [".rs"], /threshold|THRESHOLD/);

  // Taste test
  const tasteDir = path.join(RUST_SRC, "taste_test");
  const tasteFiles = walkDir(tasteDir, [".rs"]).map((f) => ({
    name: path.basename(f),
    lines: lineCount(f),
  }));

  const recentGit = getRecentGitLog("src-tauri/src/scoring/");

  let md = `# Scoring & ML Knowledge
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## Scoring Module (${scoringFiles.length} files)
| File | Lines |
|------|-------|
`;

  for (const f of scoringFiles.sort((a, b) => b.lines - a.lines)) {
    md += `| \`${f.name}\` | ${f.lines} |\n`;
  }

  md += `\n## ACE — Autonomous Context Engine (${aceFiles.length} files)\n`;
  md += `| File | Lines |\n|------|-------|\n`;
  for (const f of aceFiles.sort((a, b) => b.lines - a.lines)) {
    md += `| \`${f.name}\` | ${f.lines} |\n`;
  }

  md += `\n## Embeddings\n`;
  md += `- Main file: \`src-tauri/src/embeddings.rs\` (${embeddingLines}L)\n`;
  md += `- Provider: Local via Ollama, fallback to zero vectors\n`;

  md += `\n## Taste Test Calibration (${tasteFiles.length} files)\n`;
  for (const f of tasteFiles) {
    md += `- \`${f.name}\` (${f.lines}L)\n`;
  }

  md += `\n## Scoring Functions (${scoreCalcs.length})\n`;
  for (const sc of scoreCalcs.slice(0, 15)) {
    md += `- \`${sc.file}:${sc.line}\` — ${sc.text.slice(0, 80)}\n`;
  }

  md += `\n## Threshold References (${thresholds.length})\n`;
  for (const t of thresholds.slice(0, 10)) {
    md += `- \`${t.file}:${t.line}\` — ${t.text.slice(0, 80)}\n`;
  }

  md += `\n## Pipeline Architecture\n`;
  md += `\`\`\`\n`;
  md += `Content → Embedding → Semantic Match → PASIFA Score → Threshold → Display\n`;
  md += `   │          │            │               │              │\n`;
  md += `   └─ Parse   └─ Ollama    └─ sqlite-vec   └─ Confidence  └─ Auto-tune\n`;
  md += `      Clean      or zero     KNN search      Weighted       Dynamic\n`;
  md += `\`\`\`\n`;

  md += `\n## Critical Gotchas\n`;
  md += `- **Embedding dimensions** must match between generation and search\n`;
  md += `- **PASIFA** is confidence-weighted with auto-tuning threshold\n`;
  md += `- **preprocess_content()** in utils.rs — strip HTML, decode entities, cap 2000 chars\n`;
  md += `- **Near-misses**: extract_near_misses() populates when <3 relevant results\n`;

  md += `\n## Recent Changes\n\`\`\`\n${recentGit || "(no recent changes)"}\n\`\`\`\n`;

  return md;
}

// ---------------------------------------------------------------------------
// GENERATOR 7: Security Surface
// ---------------------------------------------------------------------------

function isTestFile(filepath) {
  return /(_tests?\.rs|tests\.rs|\.test\.|__tests__|test_|privacy_tests|hardening_error)/.test(filepath);
}

function isTestCode(entry) {
  return isTestFile(entry.file) || /\#\[cfg\(test\)\]|\#\[test\]|FAKE_|TESTKEYDONOTUSE|sk-ant-test/.test(entry.text);
}

/**
 * First line of a file's `#[cfg(test)]` module, or Infinity when it has none.
 *
 * WHY: `isTestFile` is FILENAME-only and `isTestCode` only inspects the matched
 * line's own text — neither can tell that a `.unwrap()` sits inside an inline
 * `#[cfg(test)] mod tests` block of an otherwise-production file. Rust
 * convention puts that module at the bottom, so the marker line is a reliable
 * cut point.
 *
 * Measured 2026-08-24 without this: ".unwrap() in prod code" reported 1472 when
 * the true production figure was 9 (scoring/benchmark.rs + benchmark_calibration).
 * That pinned the row's own "< 10 = OK" status permanently at REVIEW, and made
 * sentinel-scan.cjs raise a Security warning routed to 4da-rust-expert every
 * time somebody ADDED TESTS — i.e. the metric punished good behaviour.
 */
const testModuleStartCache = new Map();
function testModuleStartLine(relFile) {
  if (testModuleStartCache.has(relFile)) return testModuleStartCache.get(relFile);
  let start = Infinity;
  try {
    const lines = fs.readFileSync(path.join(ROOT, relFile), "utf-8").split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (/#\[cfg\(test\)\]/.test(lines[i])) {
        start = i + 1; // grepFiles reports 1-indexed lines
        break;
      }
    }
  } catch {
    // Unreadable: fall back to "no test module" so matches stay VISIBLE
    // (conservative — this metric must never hide production findings).
  }
  testModuleStartCache.set(relFile, start);
  return start;
}

/** True when a match is in a test file OR inside a `#[cfg(test)]` module. */
function isTestContext(entry) {
  return isTestFile(entry.file) || entry.line >= testModuleStartLine(entry.file);
}

// ---------------------------------------------------------------------------
// Secret-in-log detection
//
// The old rule was `(log|debug|info|warn|error|println).*(api_key|secret|token
// |password)` — it fired on any line that MENTIONED a secret word, which made
// all 23 hits false positives (audited 2026-08-25): LLM token COUNTS
// (`input_tokens`, `cost_per_token`), key NAMES in message text ("Keychain
// unavailable for llm_api_key"), webhook IDs, an event name
// ('synthesis-token'), and — best of all — crash_guard.rs's log line announcing
// that secrets WILL BE ZEROIZED. It also matched `info` inside
// `info.input_cost_per_token`, which is not a log call at all.
//
// What actually matters is a secret VALUE reaching a log sink. So: require a
// real log macro, and require the secret word to appear in an interpolation or
// argument position — never merely inside the message text.
// ---------------------------------------------------------------------------

/** A `//` or `///` line — documentation ABOUT code, never code itself. */
function isCommentLine(text) {
  return /^\s*\/\//.test(text);
}

const LOG_MACRO = /\b(?:log|trace|debug|info|warn|error|println|eprintln|print|eprint)\s*!/;
const SECRET_WORD = /(api[_-]?key|secret|password|passwd|token|credential|bearer)/i;

// Identifiers that CONTAIN a secret word but denote a count, a name, or an id —
// never a credential. Accepting a false negative on a plural `tokens` variable
// is the deliberate trade for removing 23 false positives.
// The metering prefixes are enumerated deliberately. A blanket `_tokens?\b`
// also swallowed `bearer_token`, `access_token`, `auth_token` and
// `refresh_token` — real credentials, silently unreportable. Caught by
// generate-knowledge.test.cjs on its first run (2026-08-26). Anything not on
// this list is treated as a credential, so the failure mode is a false
// POSITIVE (visible, fixable) rather than a false negative (silent).
const NOT_A_SECRET =
  /(\btokens\b|\b(?:input|output|prompt|completion|total|cache|cached|max|min|n|num|used|remaining|reasoning)_tokens?\b|\btokens?_(?:used|limit|count|per|remaining|in|out)\b|\bcost_per_token\b|\btoken_count\b|_id\b|\btokeniz)/i;

/** Identifiers appearing in interpolation / argument position on a log line. */
function logValueCandidates(text) {
  const candidates = [];
  // `{api_key}`, `{self.token:?}` — format-string interpolations.
  for (const m of text.matchAll(/\{([^{}]*)\}/g)) candidates.push(m[1]);
  // `field = value`, `field = %value`, `field = ?value` — tracing fields.
  for (const m of text.matchAll(
    /(?:[,(]\s*)([A-Za-z_][A-Za-z0-9_.]*)\s*=\s*[%?&]*\s*([A-Za-z_][A-Za-z0-9_.]*)/g
  )) {
    candidates.push(m[1], m[2]);
  }
  // `, api_key,` / `, api_key)` — bare tracing shorthand and positional args.
  for (const m of text.matchAll(/[,(]\s*&?\s*([A-Za-z_][A-Za-z0-9_.]*)\s*[,)]/g)) {
    candidates.push(m[1]);
  }
  return candidates;
}

/** True when a log macro puts a credential-bearing VALUE into the record. */
function logsSecretValue(entry) {
  if (!LOG_MACRO.test(entry.text)) return false;
  return logValueCandidates(entry.text).some(
    (c) => SECRET_WORD.test(c) && !NOT_A_SECRET.test(c)
  );
}

// ---------------------------------------------------------------------------
// Dynamic-SQL detection
//
// The old rule was `format!\(.*(SELECT|INSERT|UPDATE|DELETE|DROP)` anywhere in
// the line, so all 30 hits were false positives (audited 2026-08-25): prose
// containing "update" ("update to >=", "updates this week"), Windows
// `EdgeUpdate` registry paths, and `format!("{selection_pct:.1}")` matching
// "SELECT".
//
// The real distinction is POSITION. SQLite cannot bind an identifier (table or
// column), so interpolating one is expected and needs human judgement — those
// are surfaced for review. It CAN bind a value, so interpolating into a value
// position is an unambiguous injection bug — that is the CRITICAL gate.
// ---------------------------------------------------------------------------

// Format string that actually opens with SQL, not prose that mentions "update".
// NOTE: no `\s*` after the quote. Allowing leading whitespace made
// `format!(" Update to >= {f}.")` (preemption.rs) parse as an UPDATE statement
// with `>= {f}` in a value position — a CRITICAL false positive.
const SQL_FORMAT_START =
  /&?format!\s*\(\s*"(?:SELECT|INSERT|UPDATE|DELETE|DROP|CREATE|ALTER|REPLACE|WITH|PRAGMA)\b/i;

// A second, structural keyword — prose beginning with a SQL verb ("Update to
// >= 1.2") does not also contain FROM/INTO/SET/WHERE/VALUES.
const SQL_STRUCTURE = /\b(?:FROM|INTO|SET|TABLE|VALUES|WHERE|JOIN|PRAGMA)\b/i;

// Interpolation sitting where a bound parameter belongs.
// The optional quote matters: `WHERE name = '{user_input}'` is the textbook
// injection, and requiring `=` to be followed immediately by `{` missed it
// (caught by the negative-test probe, 2026-08-25).
const SQL_VALUE_INTERP =
  /(?:=\s*|\bIN\s*\(\s*|\bVALUES\s*\([^)]*|\bLIKE\s+|[<>]\s*|!=\s*)['"]?\s*\{([^{}]+)\}/gi;

// `IN ({placeholders})` expands to `?,?,?` — the CORRECT way to bind a list.
const SAFE_INTERP_NAME = /^(?:placeholders|placeholder_list|binds)$/i;

function isSqlFormat(entry) {
  return SQL_FORMAT_START.test(entry.text) && SQL_STRUCTURE.test(entry.text);
}

/** True when a value position — one SQLite could have bound — is interpolated. */
function sqlInterpolatesValue(entry) {
  for (const m of entry.text.matchAll(SQL_VALUE_INTERP)) {
    if (!SAFE_INTERP_NAME.test(m[1].trim())) return true;
  }
  return false;
}

function generateSecuritySurface() {
  // Key security patterns — separate production from test code
  // Exclude test files, error context (.with_context, .map_err), and doc comments
  const apiKeyLogs = grepFiles(RUST_SRC, [".rs"], SECRET_WORD)
    .filter((v) => !isTestContext(v))
    .filter((v) => !/(with_context|map_err|\/\/\/|\/\/ )/.test(v.text))
    .filter((v) => logsSecretValue(v));
  const allUnwraps = grepFiles(RUST_SRC, [".rs"], /\.unwrap\(\)/);
  const prodUnwraps = allUnwraps.filter((u) => !isTestContext(u));
  const testUnwraps = allUnwraps.filter((u) => isTestContext(u));
  const allPanics = grepFiles(RUST_SRC, [".rs"], /panic!\(|todo!\(|unimplemented!\(/);
  // Comment lines are documentation ABOUT panics, not panic sites. task_guard.rs
  // explains payload recovery with `/// panic!("literal") boxes a &'static str`
  // and was counted as the 5th "panic point", which alone pinned the row at
  // REVIEW (threshold is < 5). apiKeyLogs already excluded `///`; this did not.
  const prodPanics = allPanics.filter(
    (p) => !isTestContext(p) && !isCommentLine(p.text)
  );
  const unsafeBlocks = grepFiles(RUST_SRC, [".rs"], /unsafe\s*\{/);
  // Only format! calls that actually BUILD SQL (string opens with a SQL verb).
  const dynamicSql = grepFiles(RUST_SRC, [".rs"], /format!/)
    .filter((s) => !isTestContext(s))
    .filter((s) => !/(with_context|map_err|context\()/.test(s.text))
    .filter((s) => isSqlFormat(s))
    .filter((s) => /\{[^{}]+\}/.test(s.text));
  // CRITICAL: a value position was interpolated where SQLite could have bound.
  const sqlInjection = dynamicSql.filter((s) => sqlInterpolatesValue(s));
  // REVIEW: only identifiers interpolated — unbindable in SQLite, so this is
  // expected; it is listed so a new one gets human eyes, not gated as a failure.
  const sqlIdentifierInterp = dynamicSql.filter((s) => !sqlInterpolatesValue(s));
  const hardcodedSecrets = grepFiles(RUST_SRC, [".rs"], /(?:api_key|secret|password|token)\s*=\s*"/i)
    .filter((s) => !isTestContext(s) && !isTestCode(s));

  // Frontend security
  const dangerousHTML = grepFiles(REACT_SRC, [".tsx"], /dangerouslySetInnerHTML/);
  const localStorage = grepFiles(REACT_SRC, [".ts", ".tsx"], /localStorage\./);

  // Privacy checks
  const networkCalls = grepFiles(RUST_SRC, [".rs"], /reqwest|hyper|surf|ureq/);
  const telemetry = grepFiles(RUST_SRC, [".rs"], /telemetry|analytics|tracking/i);

  let md = `# Security Surface Analysis
> Auto-generated ${TIMESTAMP} — DO NOT EDIT

## Invariant Compliance
| Check | Count | Severity | Status |
|-------|-------|----------|--------|
| API key in logs | ${apiKeyLogs.length} | CRITICAL | ${apiKeyLogs.length === 0 ? "PASS" : "**FAIL**"} |
| .unwrap() in prod code | ${prodUnwraps.length} | High | ${prodUnwraps.length < 10 ? "OK" : "REVIEW"} |
| .unwrap() in test code | ${testUnwraps.length} | — | OK (expected in tests) |
| panic!/todo! in prod code | ${prodPanics.length} | High | ${prodPanics.length < 5 ? "OK" : "REVIEW"} |
| unsafe blocks | ${unsafeBlocks.length} | Medium | ${unsafeBlocks.length === 0 ? "PASS" : "REVIEW"} |
| SQL value interpolation | ${sqlInjection.length} | CRITICAL | ${sqlInjection.length === 0 ? "PASS" : "**FAIL**"} |
| SQL identifier interpolation | ${sqlIdentifierInterp.length} | Review | ${sqlIdentifierInterp.length === 0 ? "PASS" : "REVIEW (unbindable in SQLite)"} |
| Hardcoded secrets | ${hardcodedSecrets.length} | CRITICAL | ${hardcodedSecrets.length === 0 ? "PASS" : "**FAIL**"} |
| dangerouslySetInnerHTML | ${dangerousHTML.length} | High | ${dangerousHTML.length === 0 ? "PASS" : "REVIEW"} |
| localStorage usage | ${localStorage.length} | Low | INFO |

`;

  if (apiKeyLogs.length > 0) {
    md += `## API Key Logging Violations\n`;
    for (const v of apiKeyLogs) {
      md += `- \`${v.file}:${v.line}\` — ${v.text.slice(0, 100)}\n`;
    }
    md += `\n`;
  }

  if (sqlIdentifierInterp.length > 0) {
    md += `## Dynamic SQL — identifier interpolation (${sqlIdentifierInterp.length})\n`;
    md += `SQLite cannot bind a table or column name, so these MUST be interpolated.\n`;
    md += `Not a failure; confirm each identifier is a literal, a \`const\`, or a\n`;
    md += `\`&'static str\` — never user input. Audited 2026-08-25: all literal-driven.\n`;
    for (const s of sqlIdentifierInterp) {
      md += `- \`${s.file}:${s.line}\` — ${s.text.trim().slice(0, 90)}\n`;
    }
    md += `\n`;
  }

  if (prodUnwraps.length > 0) {
    md += `## .unwrap() in Production Code (${prodUnwraps.length} — review each)\n`;
    const byFile = {};
    for (const u of prodUnwraps) {
      if (!byFile[u.file]) byFile[u.file] = 0;
      byFile[u.file]++;
    }
    for (const [file, count] of Object.entries(byFile).sort((a, b) => b[1] - a[1]).slice(0, 15)) {
      md += `- \`${file}\` — ${count} occurrences\n`;
    }
    md += `\n`;
  }

  if (prodPanics.length > 0) {
    md += `## Panic Points in Production Code (${prodPanics.length})\n`;
    for (const p of prodPanics.slice(0, 10)) {
      md += `- \`${p.file}:${p.line}\` — ${p.text.slice(0, 80)}\n`;
    }
    md += `\n`;
  }

  if (sqlInjection.length > 0) {
    md += `## Potential SQL Injection Vectors\n`;
    for (const s of sqlInjection) {
      md += `- \`${s.file}:${s.line}\` — ${s.text.slice(0, 100)}\n`;
    }
    md += `\n`;
  }

  md += `## Network Surface (${networkCalls.length} references)\n`;
  md += `All network calls should respect privacy — raw user data never leaves the machine.\n`;
  const netByFile = {};
  for (const n of networkCalls) {
    if (!netByFile[n.file]) netByFile[n.file] = 0;
    netByFile[n.file]++;
  }
  for (const [file, count] of Object.entries(netByFile)
    .sort((a, b) => b[1] - a[1])
    .slice(0, 10)) {
    md += `- \`${file}\` — ${count} references\n`;
  }

  md += `\n## Privacy Boundaries\n`;
  md += `- All data processed locally — never sent to external servers\n`;
  md += `- BYOK: API keys stored in local settings.json (gitignored)\n`;
  md += `- Telemetry is local-only (never leaves machine)\n`;
  md += `- Team Relay uses E2E encryption (XChaCha20Poly1305)\n`;

  md += `\n## Key Invariants (from .ai/INVARIANTS.md)\n`;
  md += `- INV-001: API keys never logged or in error messages (CRITICAL)\n`;
  md += `- INV-002: All DB writes wrapped in transactions (HIGH)\n`;
  md += `- INV-003: All Tauri commands return Result types (HIGH)\n`;
  md += `- INV-004: All user data stays local (CRITICAL)\n`;
  md += `- INV-005: Embedding dimensions match across system (MEDIUM)\n`;

  return md;
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

function main() {
  console.log(`[generate-knowledge] Scanning codebase at ${TIMESTAMP}...`);

  const generators = {
    topology: generateTopology,
    "rust-systems": generateRustSystems,
    "react-ui": generateReactUI,
    "ipc-contracts": generateIPCContracts,
    "data-layer": generateDataLayer,
    "scoring-ml": generateScoringML,
    "security-surface": generateSecuritySurface,
  };

  let totalSize = 0;
  for (const [name, fn] of Object.entries(generators)) {
    try {
      const content = fn();
      const outPath = path.join(KNOWLEDGE_DIR, `${name}.md`);
      fs.writeFileSync(outPath, content, "utf-8");
      const size = Buffer.byteLength(content, "utf-8");
      totalSize += size;
      console.log(`  ✓ ${name}.md (${(size / 1024).toFixed(1)}KB)`);
    } catch (err) {
      console.error(`  ✗ ${name}.md — ${err.message}`);
    }
  }

  console.log(
    `\n[generate-knowledge] Done. ${Object.keys(generators).length} manifests, ${(totalSize / 1024).toFixed(1)}KB total.`
  );
}

// Only generate when invoked as a CLI. Requiring this file (from
// generate-knowledge.test.cjs) must not write 7 manifests as a side effect.
if (require.main === module) {
  main();
}

// Exported for scripts/generate-knowledge.test.cjs. These predicates decide
// whether a line is a CRITICAL security finding, and they have been wrong in
// both directions (2026-08-25 audit: 53 false positives; then a hand-written
// probe caught this file MISSING `WHERE name = '{user}'`). They are pinned by
// self-tests so neither failure can recur silently.
module.exports = {
  isTestFile,
  isCommentLine,
  logsSecretValue,
  isSqlFormat,
  sqlInterpolatesValue,
};
