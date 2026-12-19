import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
// Separate entry/config: no QA route or mock imports enter the app build.
export default defineConfig({
  plugins: [react()],
  optimizeDeps: { entries: ["scripts/qa/record-options-harness.html"] },
  server: { host: "127.0.0.1", port: 5203, strictPort: true },
});
