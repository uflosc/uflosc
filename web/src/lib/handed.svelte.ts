// SPDX-License-Identifier: AGPL-3.0-or-later
// Secrets that were made just now. They are in one answer of the server and nowhere else, so the page itself shows them: whatever
// becomes of the form they were made in, they stay until somebody says they have them.
import type { Secret } from "./api";

export type Handed = { zone: string; /** What the addresses are to the other side. */ label: string; also: string; addresses: string[]; secrets: Secret[] };

let handed = $state.raw<Handed[]>([]);

/** What is to be entered at the other side, if something is. */
export const toEnter = () => handed[0];
export const hand = (next: Handed) => void (next.secrets.length && (handed = [...handed, next]));
export const entered = () => void (handed = handed.slice(1));
