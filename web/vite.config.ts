// SPDX-License-Identifier: AGPL-3.0-or-later
// Its source maps say what is in it (scripts/licenses.py).
// The web app is built into crates/uflosc-api/web/, which that crate embeds and packs for crates.io. In development, `pnpm dev` serves it and passes
// /api and /auth on to a `uflosc serve` running on the usual port.
import { defineConfig, type Plugin } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

/** xterm.js without what our policy forbids: elements and attributes with styles. Another version of it may need another way: then the build stops. */
const xterm: Plugin = {
  name: "xterm-within-the-policy",
  enforce: "pre",
  transform: {
    filter: { id: /@xterm\/xterm\/lib\/xterm\.mjs$/ },
    handler(code) {
      const change = (from: RegExp, to: string, times: number) => {
        if (code.match(from)?.length !== times) this.error(`xterm.js is not as expected any more: ${from}`);
        code = code.replace(from, to);
      };
      change(/[\w$.]+\.createElement\("style"\)/g, "sheetOfOurs()", 3);
      change(/(\w+)\.setAttribute\("style",`\$\{\1\.getAttribute\("style"\)\|\|""\}\$\{(\w+)\};`\)/g, "$1.style.cssText+=`$${$2};`", 1);
      if (/["'`]style["'`]\)?,|<style/.test(code)) this.error("xterm.js writes styles in a way that is not known yet");
      return { code: `import{sheet as sheetOfOurs}from"/src/lib/terminal/sheet.ts";${code}`, map: null };
    },
  },
};

export default defineConfig({
  plugins: [xterm, svelte()],
  optimizeDeps: { exclude: ["@xterm/xterm"] },
  build: { outDir: "../crates/uflosc-api/web", emptyOutDir: true, assetsInlineLimit: 0, sourcemap: true },
  // The commands of the program are in api/, beside this folder.
  server: { fs: { allow: [".."] }, proxy: { "/api": { target: "http://127.0.0.1:18110", ws: true }, "/auth": "http://127.0.0.1:18110" } },
});
