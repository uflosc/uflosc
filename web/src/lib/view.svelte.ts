// SPDX-License-Identifier: AGPL-3.0-or-later
// What the middle shows: a page, which the address says after "#", and the plan drawn or as lists, which the browser remembers.
import type { Kind } from "./api";

export type Page = "overview" | "machines" | "networks" | "hosts" | "domains" | "devices" | "access" | "history";
export const PAGES: { page: Page; label: string; kinds: Kind[] }[] = [
  { page: "overview", label: "Overview", kinds: [] },
  { page: "machines", label: "Machines", kinds: ["vm"] },
  { page: "networks", label: "Networks and rules", kinds: ["network", "rule"] },
  { page: "hosts", label: "Hosts", kinds: ["host"] },
  { page: "domains", label: "Domains", kinds: ["zone", "redirect", "way", "dynamic", "reports"] },
  { page: "devices", label: "Devices", kinds: ["device", "vpn"] },
  { page: "access", label: "Access", kinds: [] },
  { page: "history", label: "History", kinds: [] },
];
export const pageOf = (kind: Kind) => PAGES.find(({ kinds }) => kinds.includes(kind))!.page;

/** Pages with something of their own in the middle, in place of the plan. */
export const OWN: Page[] = ["overview", "domains", "devices", "access", "history"];

const START = "uflosc-start";
const named = (name: string | null) => PAGES.find(({ page }) => page === name)?.page;

function first(): Page {
  try {
    return named(localStorage.getItem(START)) ?? "machines";
  } catch {
    return "machines";
  }
}

let begin = $state<Page>(first());

/** The page to begin with, where the address names none. */
export const start = () => begin;
export function setStart(next: Page) {
  // What is open now stays open.
  if (!location.hash) history.replaceState(null, "", `#${open}`);
  begin = next;
  try {
    localStorage.setItem(START, next);
  } catch {
    // Then it lasts as long as the page.
  }
}

const addressed = (): Page => named(location.hash.slice(1)) ?? begin;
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
