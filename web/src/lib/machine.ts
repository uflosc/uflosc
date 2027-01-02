// SPDX-License-Identifier: AGPL-3.0-or-later
// A machine as it is typed in its form, and what is wrong with it – the rules of uflosc-core, to say it at the field.
import { SYSTEMS, runs, type Cloud, type NewVm, type Vm } from "./api";

export const draftOf = (vm: Vm) => ({
  name: vm.name,
  system: vm.system,
  arch: vm.arch,
  cpus: vm.cpus as number | null,
  memory: (vm.memory_mib / 1024) as number | null,
  disk: vm.disk_gib as number | null,
  host: vm.host ?? "",
  leaves: vm.leaves_through ?? "",
  networks: vm.interfaces.map((at) => at.network),
  keys: vm.ssh_keys.join("\n"),
  recipe: vm.recipe ?? "",
  ways: vm.ways.map((way) => ({ name: way.name, port: way.port as number | null, host: way.host })),
  ports: vm.ports.map((port) => ({
    host: port.host,
    outside: port.outside as number | null,
    inside: port.inside as number | null,
    proxy: port.proxy ?? false,
  })),
});

export type Draft = ReturnType<typeof draftOf>;

export const fresh = (cloud: Cloud): Draft => ({
  name: "",
  system: "nixos",
  arch: "x86_64",
  cpus: 2,
  memory: 2,
  disk: 20,
  host: "",
  leaves: "",
  networks: cloud.networks.slice(0, 1).map((network) => network.id),
  keys: "",
  recipe: "",
  ways: [],
  ports: [],
});

const lines = (text: string) => text.split("\n").map((line) => line.trim()).filter(Boolean);
export const keysIn = (draft: Draft) => lines(draft.keys);

/** Hosts a machine could leave for the internet through: all machines of one host that do take the same. */
export function exits(cloud: Cloud, draft: Pick<Draft, "host" | "leaves">, id: string | null) {
  const on = cloud.hosts.find((host) => host.id === draft.host);
  if (on && on.driver !== "hypervisor") return [];
  const same = on && cloud.vms.find((vm) => vm.id !== id && vm.host === on.id && vm.leaves_through)?.leaves_through;
  return cloud.hosts.filter((host) => host.link?.endpoint && host.id !== on?.id && (!same || host.id === same));
}

export const wanted = (draft: Draft): NewVm => ({
  name: draft.name.trim(),
  system: draft.system,
  arch: draft.arch,
  cpus: draft.cpus ?? 0,
  memory_mib: Math.round((draft.memory ?? 0) * 1024),
  disk_gib: draft.disk ?? 0,
  host: draft.host || null,
  leaves_through: draft.leaves || null,
  networks: draft.networks,
  ssh_keys: keysIn(draft),
  recipe: draft.recipe.trim() || null,
  ways: draft.ways.map((way) => ({ ...way, name: way.name.trim(), port: way.port ?? 0 })),
  ports: draft.ports.map((port) => ({ ...port, outside: port.outside ?? 0, inside: port.inside ?? 0 })),
});

const KEYS = /^(ssh-ed25519|ssh-rsa|sk-ssh-ed25519@openssh\.com|sk-ecdsa-sha2-nistp256@openssh\.com|ecdsa-sha2-nistp(256|384|521)) [A-Za-z0-9+/]{30,}={0,2}( .*)?$/;
const within = (value: number | null, from: number, to: number) => value !== null && value >= from && value <= to;
const port = (value: number | null) => (within(value, 1, 65535) && Number.isInteger(value) ? "" : "A port is a number from 1 to 65535.");

/** What is wrong with a name: others of its kind may have it. */
export function misnamed(name: string, others: { name: string }[], what: string) {
  if (!name) return "It needs a name.";
  if (!/^[a-z]([a-z0-9-]{0,61}[a-z0-9])?$/.test(name))
    return "Small letters, digits and hyphens, up to 63. It starts with a letter and does not end with a hyphen.";
  return others.some((other) => other.name === name) ? `There is a ${what} called ${name} already.` : "";
}

/** What is wrong, by field; the web addresses and ports by their place. `id`: the machine itself, if it is not new. */
export function check(draft: Draft, cloud: Cloud, id: string | null): Record<string, string> {
  const wrong: Record<string, string> = {};
  const say = (field: string, text: string) => text && (wrong[field] ??= text);

  say("name", misnamed(draft.name.trim(), cloud.vms.filter((vm) => vm.id !== id), "machine"));

  if (!within(draft.cpus, 1, 256) || !Number.isInteger(draft.cpus)) say("cpus", "1 to 256");
  if (!within(draft.memory, 0.5, 16384)) say("memory", "0.5 to 16384");
  if (!within(draft.disk, 1, 1048576) || !Number.isInteger(draft.disk)) say("disk", "1 to 1048576, whole ones");

  const host = cloud.hosts.find((host) => host.id === draft.host);
  if (host && !runs(host, draft)) say("host", `${host.name} cannot run ${SYSTEMS[draft.system]} on ${draft.arch}.`);

  const bad = keysIn(draft).findIndex((key) => !KEYS.test(key));
  if (bad >= 0) say("keys", `Line ${bad + 1} is no public key of SSH. One starts with ssh-ed25519, say; the private one never belongs here.`);

  draft.ways.forEach((way, at) => {
    const label = "[a-z0-9]([a-z0-9-]*[a-z0-9])?";
    if (!new RegExp(`^(${label}\\.)+(?=[a-z])${label}$`).test(way.name.trim())) say(`way ${at} name`, "A name such as www.example.org, in small letters.");
    say(`way ${at} port`, port(way.port));
    const same = (other: { name: string }) => other.name.trim() === way.name.trim();
    const owner = cloud.vms.find((vm) => vm.id !== id && vm.ways.some(same));
    if (owner) say(`way ${at} name`, `${owner.name} has this address.`);
    else if (draft.ways.findIndex(same) < at) say(`way ${at} name`, "It is in this list twice.");
  });
  draft.ports.forEach((one, at) => {
    say(`port ${at} outside`, port(one.outside));
    say(`port ${at} inside`, port(one.inside));
    const same = (other: { host: string; outside: number | null }) => other.host === one.host && other.outside === one.outside;
    const owner = cloud.vms.find((vm) => vm.id !== id && vm.ports.some(same));
    if (owner) say(`port ${at} outside`, `${owner.name} has this port there.`);
    else if (draft.ports.findIndex(same) < at) say(`port ${at} outside`, "It is in this list twice.");
  });
  return wrong;
}
