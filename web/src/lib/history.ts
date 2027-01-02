// SPDX-License-Identifier: AGPL-3.0-or-later
// What was changed, in words.
import type { Change, Cloud, Kind, Selection } from "./api";
import { title } from "./rules";

const SAID: Record<string, string> = {
  network: "Network",
  rule: "Rule",
  vm: "Machine",
  record: "DNS record",
  transfer: "Zone transfer",
  redirect: "Redirect",
  copy: "Zone from elsewhere",
  dynamic: "DynDNS name",
  device: "Device",
  vpn: "VPN",
  announcement: "Name at a provider",
  host: "Host",
  guest: "Agent in a machine",
  host_agent: "Agent of a host",
  home: "Host of the management layer",
  console: "Console",
  consoles: "Consoles of all machines",
};

/** A kind such as `vm_set`, taken apart. */
const parts = (kind: string): [what: string, how: string] => {
  const at = kind.lastIndexOf("_");
  return at < 0 ? [kind, ""] : [kind.slice(0, at), kind.slice(at + 1)];
};

export const removed = ({ kind }: Change) => parts(kind)[1] === "removed";

/** What became of it, where that is not simply how it is now. */
export function became({ kind, what: name }: Change) {
  const [what, how] = parts(kind);
  if (how === "removed") return "removed";
  if (what === "vpn" && !name) return "switched off";
  if (!what.startsWith("console")) return "";
  return how === "on" || how === "off" ? `switched ${how}` : how;
}

/** What it was about, such as “Machine”. */
export function about({ kind }: Change) {
  const words = SAID[parts(kind)[0]] ?? kind.replaceAll("_", " ");
  return words[0]!.toUpperCase() + words.slice(1);
}

/** Somebody, as they are known. */
export const person = (by: string) => (by === "local" ? "this computer" : by);
/** Who did it. */
export const who = ({ by, by_name }: Change) => by_name ?? person(by);

/** What it was about, if that is still there under its name. */
export function there(cloud: Cloud, change: Change): Selection {
  if (removed(change)) return null;
  const named = (kind: Kind, all: { id: string; name: string }[]) => {
    const found = all.find(({ name }) => name === change.what);
    return found ? { kind, id: found.id } : null;
  };
  switch (parts(change.kind)[0]) {
    case "network":
      return named("network", cloud.networks);
    case "vm":
    case "console":
      return named("vm", cloud.vms);
    case "host":
    case "host_agent":
    case "home":
      return named("host", cloud.hosts);
    case "rule":
      return named("rule", cloud.rules.map((rule) => ({ id: rule.id, name: title(cloud, rule) })));
    case "copy":
      return named("zone", cloud.copies.map(({ zone }) => ({ id: zone, name: zone })));
    case "announcement": {
      const told = cloud.announcements.find(({ name }) => name === change.what);
      return told ? { kind: "host", id: told.host } : null;
    }
    case "device":
      return named("device", cloud.devices);
    case "vpn":
      return cloud.vpn?.name === change.what ? { kind: "vpn", id: change.what } : null;
    case "dynamic":
      return named("dynamic", cloud.dynamics);
    case "redirect":
      return named("redirect", cloud.redirects.map(({ id, names }) => ({ id, name: names[0] ?? "" })));
    default:
      return null;
  }
}
