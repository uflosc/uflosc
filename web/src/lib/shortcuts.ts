// SPDX-License-Identifier: AGPL-3.0-or-later
// What the keys do, for who looks them up.
export const JUMP = /Mac|iP/.test(navigator.platform) ? "⌘K" : "Ctrl+K";

export const KEYS: [string, [string, string][]][] = [
  ["Everywhere", [
    [JUMP, "Find or do something"],
    ["Alt+Shift+1", "Left bar"],
    ["Alt+Shift+2", "Bottom bar"],
    ["Alt+Shift+3", "Right bar"],
    ["Esc", "Close, then select nothing"],
  ]],
  ["In the designer", [
    ["Tab", "To the next thing"],
    ["Enter", "Its properties"],
    ["Arrows", "Move it"],
  ]],
  ["In the cloud on the left", [
    ["↑ ↓", "From one to the next"],
    ["← →", "Fold and unfold a host"],
    ["Enter", "Its properties"],
  ]],
  ["On the edge of a bar", [
    ["Arrows", "Wider or narrower"],
    ["Enter", "As it was at first"],
  ]],
];
