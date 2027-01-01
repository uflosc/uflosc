// SPDX-License-Identifier: AGPL-3.0-or-later
// Before anything is drawn: the theme chosen in this browser (src/lib/theme.svelte.ts). A file of its own, because the
// page's policy takes no script inside it; not a module, because those wait until the page is there.
(() => {
  let theme;
  try {
    theme = localStorage.getItem("uflosc-theme");
  } catch {
    // Without storage the system decides.
  }
  if (theme !== "light" && theme !== "dark") return;
  document.documentElement.dataset.theme = theme;
  document.querySelector('meta[name="color-scheme"]').content = theme;
})();
