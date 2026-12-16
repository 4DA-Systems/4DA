import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// Paths normalised to forward slashes and lower case: the watcher reports
// Windows paths with either separator and drive-letter case varies.
const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
const claudeDir = norm(
  decodeURIComponent(new URL("./.claude", import.meta.url).pathname).replace(/^\/([a-zA-Z]:)/, "$1"),
);
const isInside = (file: string, dir: string) => {
  const f = norm(file);
  return f === dir || f.startsWith(`${dir}/`);
};

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react(), tailwindcss()],

  define: {
    __APP_VERSION__: JSON.stringify(process.env.npm_package_version || '1.0.0'),
  },

  build: {
    // No source maps in production (smaller bundle)
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('node_modules/react-dom') || id.includes('node_modules/react/')) return 'vendor-react';
          if (id.includes('@tauri-apps/')) return 'vendor-tauri';
          if (id.includes('i18next') || id.includes('react-i18next')) return 'vendor-i18n';
          if (id.includes('zustand')) return 'vendor-store';
          if (id.includes('@tanstack/react-virtual')) return 'vendor-virtual';
        },
      },
    },
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 4444,
    strictPort: true,
    // Loopback unless TAURI_DEV_HOST names a host (mobile development). It was
    // "0.0.0.0" from the first commit, which put the dev server on every network
    // the machine is on: GHSA-p4f5-76q4-ffq7 (2026-12-16) is remote code execution
    // through exactly such a server. The app loads http://localhost:4444, which
    // reaches 127.0.0.1.
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 4445,
        }
      : undefined,
    // Compile the app's module graph when the server starts, not when the
    // window first asks for it. The window otherwise waits on its boot screen
    // while ~450 source files are transformed on request. Measured 2026-11-22
    // on a settled machine, 15 s after a server restart: 2.2 s to serve the
    // graph without this, 0.8 s with it. (The same load took 3 minutes when
    // the server started alongside everything else at sign-in; that is the
    // machine being busy, which warmup shortens but cannot remove.)
    warmup: {
      clientFiles: ["./src/main.tsx", "./src/App.tsx"],
    },
    watch: {
      // Only source files (src/, public/, index.html) should trigger HMR.
      // Any dir with runtime writes MUST be listed here or it creates an
      // infinite reload loop: write → Vite reload → React mount → write.
      ignored: [
        "**/src-tauri/**",
        "**/data/**",
        "**/temp/**",
        // THIS project's .claude/ only. The glob "**/.claude/**" also matched
        // the project root itself when the tree lives under .claude/ (every
        // agent worktree: D:/4DA/.claude/worktrees/<name>/), so a dev server
        // started in a worktree ignored ALL edits and kept serving stale code.
        (file: string) => isInside(file, claudeDir),
        "**/4da-stderr.txt",
      ],
    },
  },
}));
