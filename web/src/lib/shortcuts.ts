// SPDX-License-Identifier: AGPL-3.0-or-later
// What the keys do, for who looks them up.
export const JUMP = /Mac|iP/.test(navigator.platform) ? "⌘K" : "Ctrl+K";

export const KEYS: [string, [string, string][]][] = [
  ["Everywhere", [
    [JUMP, "Find or do something"],
    ["Alt+Shift+1", "Left bar"],
    ["Alt+Shift+2", "Bottom bar"],
    ["Alt+Shift+3", "Right bar"],
    ["Alt+Shift+4", "Terminal"],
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
  ["In the terminal", [
    ["Tab", "Complete"],
    ["→", "Take what stands there in grey"],
    ["↑ ↓", "Typed before, or through what is offered"],
    ["Ctrl+R", "Find what was typed before"],
    ["Ctrl+C", "Stop"],
    ["Ctrl+L", "Clear"],
    ["Esc, then Tab", "Out of the terminal"],
  ]],
  ["In a console", [
    ["Alt+Shift+4", "Out of it, and the bar closes"],
    ["Ctrl+Shift+C", "Copy what is marked"],
    ["All others", "Are for the machine"],
  ]],
  ["On the edge of a bar", [
    ["Arrows", "Wider or narrower"],
    ["Enter", "As it was at first"],
  ]],
];
