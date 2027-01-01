// SPDX-License-Identifier: AGPL-3.0-or-later
// Light, dark or as the system is, as in kernoid and aktujo: `data-theme` on <html> overrides the system's choice in app.css.
// It is remembered in this browser; public/theme.js reads the same key before anything is drawn.

export type Theme = "system" | "light" | "dark";

const KEY = "uflosc-theme";

function stored(): Theme {
  try {
    const value = localStorage.getItem(KEY);
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
  }
}

const current = $state({ theme: stored() });

export function theme(): Theme {
  return current.theme;
}

export function setTheme(theme: Theme): void {
  try {
    if (theme === "system") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, theme);
  } catch {
    // Without storage the choice lasts until the page is left.
  }
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]')!.content = theme === "system" ? "light dark" : theme;
  current.theme = theme;
}
