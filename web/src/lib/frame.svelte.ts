// SPDX-License-Identifier: AGPL-3.0-or-later
// The bars around the middle, as in an editor: which are shown, and how wide. The browser remembers it. Where there is little
// room, one at a time lies over the middle, and that is not remembered.
import { MediaQuery } from "svelte/reactivity";

export type Bar = "left" | "bottom" | "right";
export type Side = "terminal" | "messages" | "events" | "changes";

const KEY = "uflosc-frame";
export const SIZES: Record<Bar, { usual: number; least: number; most: number }> = {
  left: { usual: 232, least: 180, most: 420 },
  bottom: { usual: 250, least: 110, most: 900 },
  right: { usual: 340, least: 280, most: 620 },
};
/** The left bar with its signs only. */
export const RAIL = 44;

const first = {
  shown: { left: true, bottom: false, right: true } as Record<Bar, boolean>,
  size: { left: SIZES.left.usual, bottom: SIZES.bottom.usual, right: SIZES.right.usual } as Record<Bar, number>,
  rail: false,
  tab: "messages" as Side,
  /** What is folded in the tree, by id. */
  folded: [] as string[],
};

const limit = (bar: Bar, size: number) => Math.min(SIZES[bar].most, Math.max(SIZES[bar].least, Math.round(size)));

function stored(): typeof first {
  const frame = structuredClone(first);
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<typeof first>;
    for (const bar of ["left", "bottom", "right"] as const) {
      if (typeof saved.shown?.[bar] === "boolean") frame.shown[bar] = saved.shown[bar];
      if (Number.isFinite(saved.size?.[bar])) frame.size[bar] = limit(bar, saved.size![bar]);
    }
    frame.rail = saved.rail === true;
    if (["terminal", "events", "changes"].includes(saved.tab ?? "")) frame.tab = saved.tab!;
    if (Array.isArray(saved.folded)) frame.folded = saved.folded.filter((id) => typeof id === "string");
  } catch {
    // Then it is as at first.
  }
  return frame;
}

const frame = $state(stored());
const little = new MediaQuery("max-width: 900px");
let over = $state<Bar | null>(null);

function keep() {
  try {
    localStorage.setItem(KEY, JSON.stringify(frame));
  } catch {
    // Without storage it lasts until the page is left.
  }
}

export const narrow = () => little.current;
export const shown = (bar: Bar) => (narrow() ? over === bar : frame.shown[bar]);
export const rail = () => frame.rail && !narrow();
export const size = (bar: Bar) => (bar === "left" && rail() ? RAIL : frame.size[bar]);

export function show(bar: Bar, on = true) {
  if (narrow()) over = on ? bar : over === bar ? null : over;
  else {
    frame.shown[bar] = on;
    keep();
  }
}

export const toggle = (bar: Bar) => show(bar, !shown(bar));

/** Takes the bar away that lies over the middle; says whether there was one. */
export function uncover() {
  const was = narrow() && !!over;
  over = null;
  return was;
}

export function setRail(on: boolean) {
  frame.rail = on;
  keep();
}

/** As wide or high as somebody drags it; the left one becomes its signs where it is too narrow for words. */
export function setSize(bar: Bar, to: number) {
  if (bar === "left") frame.rail = to < 130;
  if (!rail()) frame.size[bar] = limit(bar, to);
  keep();
}

export function usualSize(bar: Bar) {
  if (bar === "left") frame.rail = false;
  frame.size[bar] = SIZES[bar].usual;
  keep();
}

/** The bars as they were at first. What is folded in the tree stays. */
export function resetFrame() {
  Object.assign(frame, structuredClone({ ...first, folded: $state.snapshot(frame.folded) }));
  over = null;
  keep();
}

export const tab = () => frame.tab;
export function setTab(tab: Side) {
  frame.tab = tab;
  keep();
}

export const folded = (id: string) => frame.folded.includes(id);
export function fold(id: string, on: boolean) {
  frame.folded = on ? [...frame.folded.filter((other) => other !== id), id] : frame.folded.filter((other) => other !== id);
  keep();
}
