// SPDX-License-Identifier: AGPL-3.0-or-later
// The lines somebody typed before, for them in this browser only. They can be forgotten, and not kept at all: then they last as long as
// the page.
const KEY = "uflosc-terminal";
const MOST = 500;
/** What looks like a secret is not stored. No command asks for one: this is for a slip of the hand. */
const SECRET = /pass(word|phrase)?\b|secret|token|private|credential|api.?key|bearer|-----|[A-Za-z0-9+/_=-]{32,}/i;

let who: string | undefined;
const earlier = $state({ keep: true, lines: [] as string[] });

function store() {
  const lines = earlier.keep ? earlier.lines.filter((line) => !SECRET.test(line)) : [];
  try {
    localStorage.setItem(KEY, JSON.stringify({ who, keep: earlier.keep, lines }));
  } catch {
    // Then they last as long as the page.
  }
}

/** Reads what is kept of this person. Somebody else's lines are gone once another one is here. */
export function open(account: string) {
  if (who === account) return;
  who = account;
  earlier.lines = [];
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") as { who?: string; keep?: boolean; lines?: string[] };
    earlier.keep = saved.keep !== false;
    if (saved.who === who && earlier.keep && Array.isArray(saved.lines)) earlier.lines = saved.lines.filter((line) => typeof line === "string");
    else if (saved.lines?.length) store();
  } catch {
    // Then there are none.
  }
}

/** Oldest first. */
export const lines = () => earlier.lines;
export const keeps = () => earlier.keep;

export function remember(line: string) {
  earlier.lines = [...earlier.lines.filter((other) => other !== line), line].slice(-MOST);
  store();
}

export function setKeep(on: boolean) {
  earlier.keep = on;
  store();
}

export function forget() {
  earlier.lines = [];
  store();
}
