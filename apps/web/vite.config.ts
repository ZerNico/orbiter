import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Where /api goes in development: the headless server from `pnpm dev`, or the dev desktop app's
// own server when Tauri runs Vite for `pnpm dev:desktop` (it sets TAURI_ENV_*).
const server =
  process.env.ORBITER_URL ??
  (process.env.TAURI_ENV_PLATFORM ? "http://127.0.0.1:7417" : "http://127.0.0.1:7419");

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    proxy: { "/api": { target: server, ws: true } },
  },
});
