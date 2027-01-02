// SPDX-License-Identifier: AGPL-3.0-or-later
// What the middle shows: a page, which the address says after "#", and the plan drawn or as lists, which the browser remembers.
import type { Kind } from "./api";

export type Page = "overview" | "machines" | "networks" | "hosts";
export const PAGES: { page: Page; label: string; kinds: Kind[] }[] = [
  { page: "overview", label: "Overview", kinds: [] },
  { page: "machines", label: "Machines", kinds: ["vm"] },
  { page: "networks", label: "Networks and rules", kinds: ["network", "rule"] },
  { page: "hosts", label: "Hosts", kinds: ["host"] },
];
export const pageOf = (kind: Kind) => PAGES.find(({ kinds }) => kinds.includes(kind))!.page;

const addressed = (): Page => PAGES.find(({ page }) => `#${page}` === location.hash)?.page ?? "machines";
let open = $state<Page>(addressed());
addEventListener("hashchange", () => (open = addressed()));

export const page = () => open;
export function setPage(next: Page) {
  if (next !== open) location.hash = next;
  open = next;
}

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
