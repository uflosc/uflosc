// SPDX-License-Identifier: AGPL-3.0-or-later
// Rules in words, and what they mean for one machine. Whether somebody reaches somebody the server says (`/reach`).
import type { Cloud, Network, Outside, Rule, Service, Side, Vm } from "./api";

/** What people call the usual ports. */
const KNOWN: Record<string, number> = { SSH: 22, HTTP: 80, HTTPS: 443, PostgreSQL: 5432 };

/** A service while it is being chosen: one of the usual ones by name, or `tcp` or `udp` with ports as they are typed. */
export type Draft = { what: string; ports: string };

export const CHOICES = [
  ...Object.keys(KNOWN).map((name) => ({ what: name, label: name })),
  { what: "ping", label: "Ping" },
  { what: "tcp", label: "TCP port …" },
  { what: "udp", label: "UDP port …" },
  { what: "all", label: "Everything" },
];

/** Whether the ports have to be typed. */
export const typed = (what: string) => what === "tcp" || what === "udp";

const ports = ({ from, to }: { from: number; to: number }) => (from === to ? `${from}` : `${from}-${to}`);
const usual = (service: Service) =>
  service.kind === "tcp" && service.from === service.to
    ? Object.keys(KNOWN).find((name) => KNOWN[name] === service.from)
    : undefined;

export const draftOf = (service: Service): Draft => {
  const name = usual(service);
  if (name) return { what: name, ports: "" };
  return { what: service.kind, ports: service.kind === "tcp" || service.kind === "udp" ? ports(service) : "" };
};

/** The service somebody chose; none: what was typed is no port. */
export function serviceOf({ what, ports }: Draft): Service | undefined {
  const known = KNOWN[what];
  if (known) return { kind: "tcp", from: known, to: known };
  if (what === "ping" || what === "all") return { kind: what };
  const found = /^\s*(\d{1,5})(?:\s*-\s*(\d{1,5}))?\s*$/.exec(ports);
  const [from, to] = [Number(found?.[1]), Number(found?.[2] ?? found?.[1])];
  if (!found || from < 1 || to > 65535 || from > to) return undefined;
  return { kind: what === "udp" ? "udp" : "tcp", from, to };
}

export const say = (service: Service) => {
  if (service.kind === "ping") return "ping";
  if (service.kind === "all") return "everything";
  return usual(service) ?? `${service.kind.toUpperCase()} ${ports(service)}`;
};

export const services = (rule: Rule) => rule.services.map(say).join(", ");

/** The first service and how many more, where there is little room. */
export const brief = ({ services: [first, ...more] }: Rule) =>
  `${first ? say(first) : ""}${more.length ? ` +${more.length}` : ""}`;

export const nameOf = (cloud: Cloud, side: Side) =>
  ({ vm: cloud.vms, network: cloud.networks, device: cloud.devices })[side.kind].find(({ id }) => id === side.id)?.name ?? "?";

export const title = (cloud: Cloud, rule: Pick<Rule, "from" | "to">) =>
  `${nameOf(cloud, rule.from)} → ${nameOf(cloud, rule.to)}`;

const inside = (vm: Vm | undefined, network: string) => !!vm?.interfaces.some((at) => at.network === network);
const isOpen = (cloud: Cloud, network: string) => cloud.networks.some(({ id, closed }) => id === network && !closed);

/** Whether everybody a rule means is in one network. */
const within = (cloud: Cloud, side: Side, network: string) =>
  side.kind === "network" ? side.id === network : inside(cloud.vms.find(({ id }) => id === side.id), network);

/** The open network that makes a rule needless: both sides are in it. */
export const needless = (cloud: Cloud, from: Side, to: Side) =>
  cloud.networks.find(({ id, closed }) => !closed && within(cloud, from, id) && within(cloud, to, id));

/** The rules that may let somebody in to a machine: those that name it, or a network as far as that counts for it. */
export const into = (cloud: Cloud, vm: Vm) =>
  cloud.rules.filter(({ from, to }) => {
    if (to.kind === "vm") return to.id === vm.id;
    return inside(vm, to.id) && (vm.interfaces[0]?.network === to.id || within(cloud, from, to.id));
  });

/** The rules that name a network, and those between machines in it. */
export const about = (cloud: Cloud, network: string) =>
  cloud.rules.filter(({ from, to }) =>
    [from.id, to.id].includes(network) || (within(cloud, from, network) && within(cloud, to, network)),
  );

/** The machines of a network that reach some other one there only because it is open. */
export function apart(cloud: Cloud, network: string) {
  const members = cloud.vms.filter((vm) => inside(vm, network));
  const meet = (a: Vm, b: Vm) =>
    a.interfaces.some((at) => at.network !== network && isOpen(cloud, at.network) && inside(b, at.network));
  return members.filter((vm) => members.some((other) => other.id !== vm.id && !meet(vm, other)));
}

/** The hosts with an agent that have not said yet that they enforce the rules as they are now. */
export const waiting = (cloud: Cloud) =>
  cloud.host_agents
    .filter((agent) => agent.ruled === false)
    .map((agent) => cloud.hosts.find((host) => host.id === agent.host)?.name ?? "?");

/** What a network lets its machines reach outside the cloud, in words. */
export const OUTSIDE: Record<Outside, string> = {
  internet: "The internet only",
  all: "Everything",
  nothing: "Nothing",
};

/** Whether a machine leaves the cloud through a computer whose network is not uflosc's: then nobody asks its network. */
export const elsewhere = (cloud: Cloud, vm: Vm) => {
  const host = cloud.hosts.find(({ id }) => id === vm.host);
  return !!host && host.driver !== "hypervisor";
};

/** The network that says what a machine reaches outside: its first. The rule of uflosc-core, to show it at once. */
export const wayOut = (cloud: Cloud, vm: Vm): Network | undefined =>
  elsewhere(cloud, vm) ? undefined : cloud.networks.find(({ id }) => id === vm.interfaces[0]?.network);
