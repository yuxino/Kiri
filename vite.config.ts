import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { compactTranslationsPlugin } from "./scripts/compact-translations.mjs";

// Tauri expects a fixed port in dev; production builds are static files.
const host = process.env.TAURI_DEV_HOST;
// Keep WKWebView and WebView2 support independent of Vite's moving defaults.
const webviewTargets = ["safari16", "chrome105"];

export default defineConfig({
  plugins: [compactTranslationsPlugin(import.meta.dirname), react()],
  build: {
    target: webviewTargets,
    cssTarget: webviewTargets,
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // Don't watch the Rust side.
      ignored: ["**/src-tauri/**"],
    },
  },
});
