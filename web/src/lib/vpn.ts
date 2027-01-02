// SPDX-License-Identifier: AGPL-3.0-or-later
// The way in for devices of people: how it is, and the pair of keys a device gets. The private one is made here, in the browser, and goes
// nowhere else: the server learns the public one only.
import { x25519 } from "@noble/curves/ed25519.js";
import { type Cloud, type Side } from "./api";
import { nameOf } from "./rules";
import { certified, hostName, type Says } from "./zones";

export type Vpn = NonNullable<Cloud["vpn"]>;

/** What keeps devices out, as a sentence. */
export function lacking(cloud: Cloud, { lacks, host }: Vpn): string {
  const at = hostName(cloud, host);
  return {
    login: "The management layer has no login, or its own computer does not reach it: nobody is let in.",
    home: "The management layer runs on no host of this cloud, or that host has no link: devices cannot get to it.",
    link: `${at} has no link yet, or nobody knows where it is.`,
    agent: `The agent of ${at} is too old for devices, or was not heard from yet.`,
    none: "",
  }[lacks ?? "none"];
}

export function entering(vpn: Vpn): Says {
  if (vpn.lacks) return { state: vpn.lacks === "link" || vpn.lacks === "agent" ? "working" : "problem", says: "nobody gets in yet" };
  const { state, says } = certified(vpn);
  return state === "online" ? { state, says: "devices get in" } : { state, says: says === "none yet" ? "waits for its certificate" : says };
}

export const rulesOf = (cloud: Cloud, device: string) => cloud.rules.filter(({ from }) => from.kind === "device" && from.id === device);
/** Where it gets, by name. */
export const gets = (cloud: Cloud, device: string) => ["the designer", ...new Set(rulesOf(cloud, device).map(({ to }: { to: Side }) => nameOf(cloud, to)))];

export const SYSTEMS = { phone: "Phone or tablet", mac: "Mac", linux: "Linux", windows: "Windows" } as const;

export type Pair = { secret: string; public: string };

const base64 = (bytes: Uint8Array) => btoa(String.fromCharCode(...bytes));

/** A new pair of keys. Not WebCrypto's: browsers keep that from pages without HTTPS, which the designer in one's own house is. */
export function pair(): Pair {
  const secret = crypto.getRandomValues(new Uint8Array(32));
  // As `wg genkey` writes it: the bits that X25519 sets by itself are set already.
  secret[0]! &= 248;
  secret[31] = (secret[31]! & 127) | 64;
  return { secret: base64(secret), public: base64(x25519.getPublicKey(secret)) };
}

/** What the server writes where the private key belongs. */
const PLACE = "PRIVATE_KEY_OF_THIS_DEVICE";

/** The configuration with the private key in it; nothing if it has not one place for it. */
export function filled(configuration: string, secret: string): string {
  const parts = configuration.split(PLACE);
  return parts.length === 2 ? parts.join(secret) : "";
}

/** What goes into the link, as it stands in a configuration. */
export const routes = (configuration: string) => /^AllowedIPs = .*$/m.exec(configuration)?.[0] ?? "";
