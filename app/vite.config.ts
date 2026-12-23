import { defineConfig } from "vite";

// The Tauri window loads this dev server, so the port is fixed.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2022" },
});
