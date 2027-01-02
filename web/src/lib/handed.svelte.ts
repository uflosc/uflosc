// SPDX-License-Identifier: AGPL-3.0-or-later
// Secrets that were made just now. They are in one answer of the server and nowhere else, so the page itself shows them: whatever
// becomes of the form they were made in, they stay until somebody says they have them.
import type { Made, Secret } from "./api";

export type Entry = { label: string; /** What others call it, or where it goes. */ also?: string; text: string };
export type Handed = { title: string; what: "secret" | "password"; entries: Entry[] };

let handed = $state.raw<Handed[]>([]);

/** What is to be entered elsewhere, if something is. */
export const toEnter = () => handed[0];
const hand = (next: Handed) => void (handed = [...handed, next]);
export const entered = () => void (handed = handed.slice(1));

/** Keys for the other side of a zone; `label` says what the addresses are to it. */
export function handKeys(zone: string, { label, also, addresses }: { label: string; also?: string; addresses: string[] }, secrets: Secret[]) {
  if (!secrets.length) return;
  const keys = secrets.flatMap(({ name, algorithm, secret }): Entry[] => [
    { label: "Name of the key", text: name },
    { label: "Algorithm", text: algorithm },
    { label: "Secret", text: secret },
  ]);
  const at = addresses.map((text): Entry => ({ label, ...(also && { also }), text }));
  hand({ title: "Enter this at the other side", what: "secret", entries: [{ label: "Zone", text: zone }, ...at, ...keys] });
}

/** What a device needs to report, but for its password. */
export const atDevice = (url: string, { name, user }: { name: string; user: string }): Entry[] => [
  { label: "Name", also: "host name, domain", text: name },
  { label: "User", text: user },
  { label: "Address to report at", text: `${url}?hostname=${name}` },
  {
    label: "In a FRITZ!Box instead",
    also: "Internet → Permit Access → DynDNS, user-defined: as it stands",
    text: `${url.replace("https://", "https://<username>:<pass>@")}?hostname=<domain>&myip=<ipaddr>,<ip6addr>`,
  },
];

export function handPassword({ dynamic, password, url }: Made) {
  const [name, user, ...rest] = atDevice(url ?? "", dynamic);
  hand({ title: "Enter this at the device", what: "password", entries: [name!, user!, { label: "Password", text: password }, ...(url ? rest : [])] });
}
