// SPDX-License-Identifier: AGPL-3.0-or-later
// The plan drawn or as lists: the browser remembers the choice, as with the theme.

export type View = "designer" | "list";

const KEY = "uflosc-view";

function saved(): View {
  try {
    return localStorage.getItem(KEY) === "list" ? "list" : "designer";
  } catch {
    return "designer";
  }
}

let chosen = $state<View>(saved());

export const view = () => chosen;

export function setView(next: View) {
  chosen = next;
  try {
    localStorage.setItem(KEY, next);
  } catch {
    // Then it lasts as long as the page.
  }
}
