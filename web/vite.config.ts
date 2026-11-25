import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  build: {
    target: "es2022",
    sourcemap: false,
    rollupOptions: {
      // `ink` is the handwriting the relay adds to another tool's page; it is asked for by
      // a fixed name, so it carries no hash.
      input: { main: "index.html", ink: "src/ink/overlay.ts" },
      output: { entryFileNames: (chunk) => (chunk.name === "ink" ? "ink.js" : "assets/[name]-[hash].js") },
    },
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
