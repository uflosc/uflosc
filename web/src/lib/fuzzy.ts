// SPDX-License-Identifier: AGPL-3.0-or-later
// Finds what somebody means from a few letters of it, in their order.

/** Where the letters are in the text, and how well they fit: more is better; nothing if they are not there. */
export function fuzzy(letters: string, text: string): { at: number[]; score: number } | undefined {
  const [find, inside] = [letters.toLowerCase().replace(/\s+/g, ""), text.toLowerCase()];
  const together = inside.indexOf(letters.toLowerCase().trim());
  if (together >= 0) {
    const begins = together === 0 ? 60 : /[^a-z0-9]/.test(inside[together - 1]!) ? 40 : 20;
    return { at: [...letters.trim()].map((_, nth) => together + nth), score: 100 + begins - text.length / 10 };
  }
  const at: number[] = [];
  let score = 0;
  for (const letter of find) {
    const next = inside.indexOf(letter, (at.at(-1) ?? -1) + 1);
    if (next < 0) return undefined;
    if (next === (at.at(-1) ?? -2) + 1) score += 4;
    else if (next === 0 || /[^a-z0-9]/.test(inside[next - 1]!)) score += 6;
    at.push(next);
  }
  return { at, score: score - text.length / 10 };
}
