import preact from "@preact/preset-vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [preact()],
  // relative asset paths so the same build works inside a browser extension
  base: "./",
  server: { proxy: { "/api": "http://127.0.0.1:8080" } },
});
