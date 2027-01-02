// SPDX-License-Identifier: AGPL-3.0-or-later
// Its source maps say what is in it (scripts/licenses.py).
// The web app is built into crates/uflosc-api/web/, which that crate embeds and packs for crates.io. In development, `pnpm dev` serves it and passes
// /api and /auth on to a `uflosc serve` running on the usual port.
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig({
  plugins: [svelte()],
  build: { outDir: "../crates/uflosc-api/web", emptyOutDir: true, assetsInlineLimit: 0, sourcemap: true },
  // The commands of the program are in api/, beside this folder.
  server: { fs: { allow: [".."] }, proxy: { "/api": "http://127.0.0.1:18110", "/auth": "http://127.0.0.1:18110" } },
});
