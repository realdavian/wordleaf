import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  // The oldest system the app runs on is macOS 14, whose web view is that of Safari 17.
  build: { target: "safari17", assetsInlineLimit: 0 },
  test: { environment: "jsdom", setupFiles: ["tests/setup.ts"], css: false },
});
