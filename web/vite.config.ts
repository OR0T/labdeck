import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import type { Plugin } from "vite";

/** Writes the names of the app's scripts and style sheets, which src/ahead.ts fetches. */
const ahead: Plugin = {
  name: "labdeck-ahead",
  generateBundle: {
    // After Vite has taken out the scripts that only stood for a style sheet.
    order: "post",
    handler(_, bundle) {
      const parts = Object.values(bundle).map((part) => part.fileName).filter((name) => /^assets\/.*\.(m?js|css)$/.test(name));
      this.emitFile({ type: "asset", fileName: "ahead.json", source: JSON.stringify(parts.sort().map((name) => `/${name}`)) });
    },
  },
};

export default defineConfig({
  plugins: [react(), ahead],
  build: {
    target: "es2022",
    sourcemap: false,
  },
  server: {
    port: 5173,
    proxy: {
      "/api": "http://127.0.0.1:8770",
      "/ws": { target: "ws://127.0.0.1:8770", ws: true },
    },
  },
  test: { environment: "jsdom", include: ["src/**/*.test.{ts,tsx}"], setupFiles: ["src/test-setup.ts"] },
});
