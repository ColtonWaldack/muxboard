import { homedir } from "node:os";
import { defineConfig } from "vite";
import { daemonBridge } from "./dev/bridge.ts";

const liveDir = process.env.MB_LIVE_DIR;
const platform = { win32: "windows", darwin: "macos" }[process.platform as string] ?? process.platform;

// The Tauri window loads this dev server, so the port is fixed.
export default defineConfig({
  clearScreen: false,
  // Checks that run side by side each need their own, or they rebuild it under each other.
  cacheDir: process.env.MB_VITE_CACHE ?? "node_modules/.vite",
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "es2022" },
  define: { __MB_LIVE__: JSON.stringify(liveDir ? { home: homedir(), platform } : null) },
  plugins: liveDir ? [daemonBridge(liveDir)] : [],
});
