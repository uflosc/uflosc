// SPDX-License-Identifier: AGPL-3.0-or-later
// Domains: zones of DNS and the web addresses of machines, and how they are for others.
import { agentOn, api, type Announced, type Cloud, type Dynamic, type Fetched, type Host, type NewHost, type Way, type Zone } from "./api";

export const within = (name: string, zone: string) => name === zone || name.endsWith(`.${zone}`);
/** The zone of the cloud a name is in, the closest one. */
export const zoneOf = (cloud: Cloud, name: string) =>
  cloud.zones.filter((zone) => within(name, zone.name)).sort((a, b) => b.name.length - a.name.length)[0];
/** As one writes it in the zone. */
export const short = (name: string, zone: string) => (name === zone ? "@" : name.slice(0, -zone.length - 1));
export const tidy = (name: string) => name.trim().replace(/\.$/, "").toLowerCase();
/** Short or whole, as it was typed: with the zone at the end it is the whole one already. */
export function whole(typed: string, zone: string) {
  const name = tidy(typed);
  return name === "" || name === "@" ? zone : within(name, zone) ? name : `${name}.${zone}`;
}

/** Of those that are managed here, and of those that hosts fetch: no two have the same. */
export const zoneNames = (cloud: Cloud) => [...cloud.zones.map(({ name }) => name), ...cloud.copies.map(({ zone }) => zone)];

/** How many names others use. */
export const domains = (cloud: Cloud) =>
  cloud.zones.length + cloud.copies.length + cloud.ways.length + cloud.redirects.flatMap(({ names }) => names).length +
  cloud.dynamics.length + (cloud.updates ? 1 : 0);

export const hostName = (cloud: Cloud, id: string) => cloud.hosts.find((host) => host.id === id)?.name ?? "?";
/** The hosts everybody reaches: only they can answer for a zone. */
export const gates = (cloud: Cloud) => cloud.hosts.filter((host) => host.link?.endpoint);
/** Where such a host is reached: now, if that changes. */
export function addressesOf(cloud: Cloud, host: Host | undefined) {
  const now = cloud.changing.find((one) => one.host === host?.id);
  return (now ? [now.ipv4, now.ipv6] : planned(host)).filter((address) => !!address) as string[];
}
const planned = (host: Host | undefined) => [host?.link?.endpoint?.replace(/:\d+$/, "").replace(/^\[|\]$/g, ""), host?.ipv6];
/** Where others reach its link, as it is now; its port stays the same. */
export function reached(cloud: Cloud, host: Host) {
  const planned = host.link?.endpoint;
  const now = cloud.changing.find((one) => one.host === host.id);
  const at = now?.ipv4 ?? (now?.ipv6 && `[${now.ipv6}]`);
  return planned && at ? `${at}${planned.match(/:\d+$/)?.[0] ?? ""}` : planned;
}

/** The entry of DNS for an address. */
export const entry = (name: string, address: string) => `${name} ${address.includes(":") ? "AAAA" : "A"} ${address}`;

/** The redirect a name belongs to. */
export const redirectOf = (cloud: Cloud, name: string) => cloud.redirects.find(({ names }) => names.includes(name));

export const recordsIn = (cloud: Cloud, zone: string) => cloud.records.filter((record) => zoneOf(cloud, record.name)?.name === zone);
export const transfersOf = (cloud: Cloud, zone: string) => cloud.transfers.filter((transfer) => transfer.zone === zone);

/** Hosts that do not sign yet: before all do, the domain above must not say that they do. */
export const unsigned = (cloud: Cloud, zone: Zone) => [
  ...new Set(zone.servers.filter((server) => !server.signed).map((server) => hostName(cloud, server.host))),
];

/** In a word, with its sign. */
export type Says = { state: "online" | "problem" | "working" | "planned"; says: string };

export function delegated({ delegation, servers }: Zone): Says {
  const { state, found } = delegation;
  if (state === "missing") return { state: "working", says: "not handed over" };
  if (state === "other") return { state: "problem", says: servers.some(({ name }) => found.includes(name)) ? "entered wrong" : "leads elsewhere" };
  if (state === "unknown") return { state: "planned", says: "not known" };
  return { state: "online", says: "handed over" };
}

export function secured(cloud: Cloud, zone: Zone): Says {
  const { ds } = zone.delegation;
  if (ds === "wrong") return { state: "problem", says: "wrong entry" };
  if (zone.foreign.some(({ problem }) => problem)) return { state: ds === "right" ? "problem" : "working", says: "not at all servers" };
  if (ds === "right") return { state: "online", says: "protected" };
  if (unsigned(cloud, zone).length || !zone.ds) return { state: "planned", says: "not yet" };
  return ds === "none" ? { state: "working", says: "entry missing" } : { state: "planned", says: "not known" };
}

export function leads({ dns }: Pick<Way, "dns">): Says {
  if (dns.state === "here") return { state: "online", says: "leads here" };
  if (dns.state === "elsewhere") return { state: "problem", says: dns.found[0] ? `leads to ${dns.found[0]}` : "leads elsewhere" };
  return dns.state === "missing" ? { state: "problem", says: "no entry" } : { state: "planned", says: "not known" };
}

/** Where a name leads whose address a device reports. */
export function reported({ ipv4, ipv6, problem }: Dynamic): Says {
  const at = [ipv4, ipv6].filter((address) => !!address).join(", ");
  return { state: problem ? "problem" : at ? "online" : "planned", says: at || "nothing reported yet" };
}

/** What a provider elsewhere made of what a host told it. */
export function taken({ addresses, problem, stopped }: Announced): Says & { title: string } {
  const at = addresses.join(" and ");
  const title = stopped ? "The provider refused" : problem ? "The provider did not take it yet" : at ? `Leads to ${at}` : "Not told yet";
  return { state: problem ? "problem" : at ? "online" : "working", says: stopped ? "refused" : problem ? "not taken yet" : at || "not told yet", title };
}

/** How one host is doing with a zone that is managed elsewhere. */
export function arrived(cloud: Cloud, { host, serial, expired, problem }: Fetched["hosts"][number]): Says {
  if (!agentOn(cloud, host)) return { state: "planned", says: "has not joined" };
  if (expired) return { state: "problem", says: "too old to answer with" };
  if (problem) return { state: "problem", says: serial == null ? "does not get it" : "gets nothing new" };
  return serial == null ? { state: "working", says: "is fetching it" } : { state: "online", says: "has it" };
}

/** The same of all its hosts. */
export function fetched(cloud: Cloud, { hosts }: Fetched): Says {
  if (hosts.length === 1) {
    const only = arrived(cloud, hosts[0]!);
    return only.state === "online" ? { ...only, says: "fetched" } : only;
  }
  const states = hosts.map((host) => arrived(cloud, host).state);
  const here = hosts.filter(({ serial, expired }) => serial != null && !expired).length;
  const state = (["problem", "working", "planned"] as const).find((state) => states.includes(state)) ?? "online";
  return { state, says: here === hosts.length ? (state === "problem" ? "gets nothing new" : "fetched") : `at ${here} of ${hosts.length} hosts` };
}

/** What the other side enters for it: where the hosts answer. */
export const answering = ({ hosts }: Fetched) => ({
  label: "Fetched by",
  also: "secondary, slave; told of changes",
  addresses: [...new Set(hosts.flatMap(({ address, ipv6 }) => [address, ipv6].filter((at) => !!at) as string[]))],
});

const DAY = 86_400_000;

export function certified({ certificate, problem }: Pick<Way, "certificate" | "problem">): Says {
  if (!certificate) return problem ? { state: "problem", says: "no certificate" } : { state: "planned", says: "none yet" };
  const days = Math.floor((certificate.not_after_ms - Date.now()) / DAY);
  if (days < 0) return { state: "problem", says: "ran out" };
  return { state: problem ? "problem" : "online", says: days === 1 ? "1 day left" : `${days} days left` };
}

/** Writes what a host answers for: its zones, and its names in one of them; no names: it does not answer for that one. */
export function answers(cloud: Cloud, host: Host, zone: string, names: string[] | null) {
  const { [zone]: _, ...others } = host.name_servers ?? {};
  const rest = host.zones.filter((name) => name !== zone);
  const body: NewHost = {
    name: host.name,
    system: host.system,
    arch: host.arch,
    driver: host.driver,
    endpoint: host.link?.endpoint ?? null,
    ipv6: host.ipv6 ?? null,
    zones: names ? [...rest, zone] : rest,
    name_servers: names?.length ? { ...others, [zone]: names } : others,
  };
  // What is not about the zone stays as it is here: never over what somebody else wrote since.
  return api.PUT("/api/v1/hosts/{id}", { params: { path: { id: host.id }, header: match(cloud.revisions[host.id]) }, body });
}

/** Only if it is still as it was seen. */
export const match = (revision: string | undefined) => (revision ? { "If-Match": `"${revision}"` } : {});
