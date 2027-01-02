// SPDX-License-Identifier: AGPL-3.0-or-later
// What the commands answer: the words of the program (crates/uflosc/src/commands.rs), to the letter, and in them what is known here as
// something to click. Two places say the same thing: who changes one changes the other.
import { agentOn, guestOf, hostState, madeOf, stateOf, type Change, type Cloud, type Kind, type Preview, type Reach, type Selection, type Since, type Vm, type Way } from "../api";
import { addressesOf, reported } from "../zones";

export type Tone = "dim" | "good" | "bad" | "mark" | "strong";
/** A part of a line: what it leads to, or a command it writes. */
export type Piece = { text: string; tone?: Tone; to?: Selection; put?: string };
export type Cell = string | Piece | Piece[];
export type Line = Piece[];
/** A table is not broken where it is too wide: it can be moved. */
export type Answer = { lines: Line[]; table?: true };

/** Something of somebody else on one line. */
const line = (text: string) => text.replaceAll("\n", " ").replace(/\p{Cc}/gu, "");
const pieces = (cell: Cell): Piece[] =>
  (Array.isArray(cell) ? cell : [typeof cell === "string" ? { text: cell } : cell]).map((piece) => ({ ...piece, text: line(piece.text) }));
const width = (cell: Piece[]) => cell.reduce((sum, { text }) => sum + [...text].length, 0);
const orDash = (cell: Cell): Cell => (width(pieces(cell)) ? cell : "–");

const joined = (all: Piece[]): Piece[] => all.flatMap((piece, at) => (at ? [{ text: ", " }, piece] : [piece]));

/** A table with a line of titles. */
export function table(titles: string[], rows: Cell[][]): Answer {
  const all = [titles.map((title): Piece[] => [{ text: title.toUpperCase(), tone: "dim" }]), ...rows.map((row) => row.map(pieces))];
  const widths = titles.map((_, at) => Math.max(...all.map((row) => width(row[at]!))));
  const lines = all.map((row) =>
    row.flatMap((cell, at) => {
      const more = at < row.length - 1 ? " ".repeat(widths[at]! - width(cell) + 2) : "";
      return more ? [...cell, { text: more }] : cell;
    }),
  );
  return { lines, table: true };
}

/** A moment, in UTC. */
export const moment = (time_ms: number) => new Date(time_ms).toISOString().slice(0, 16).replace("T", " ");

const TONES: Record<string, Tone> = { running: "good", online: "good", problem: "bad", "host offline": "bad", offline: "bad", working: "mark" };
const toned = (state: string): Piece => ({ text: state, tone: TONES[state] });

/** The names of a cloud, each leading to what it names. */
export function there(cloud: Cloud) {
  const named = (kind: Kind, all: { id: string; name: string }[]) => (id: string) => {
    const one = all.find((one) => one.id === id);
    return { text: one?.name ?? id, ...(one && { to: { kind, id } }) } as Piece;
  };
  const vm = named("vm", cloud.vms);
  const network = named("network", cloud.networks);
  const host = named("host", cloud.hosts);
  return {
    vm,
    network,
    host,
    side: ({ kind, id }: { kind: "network" | "vm" | "device"; id: string }): Piece => {
      // A device leads nowhere: nothing shows it yet.
      const device = () => ({ text: cloud.devices.find((device) => device.id === id)?.name ?? id });
      const one = { vm, network, device }[kind](id);
      return { ...one, text: `${kind}.${one.text}` };
    },
  };
}

function why(cloud: Cloud, vm: Vm): string | undefined {
  const [state, made] = [stateOf(cloud, vm), madeOf(cloud, vm)];
  if (state === "working") return made?.doing ?? undefined;
  if (state !== "problem") return undefined;
  const problem = guestOf(cloud, vm.id)?.problem ?? undefined;
  return vm.power ? (made?.problem ?? problem ?? "it is not there any more") : problem;
}

const ENTERED = { right: "entered above", other: "entered above in another way", missing: "not entered above", unknown: "not known" };
const LEADS = { here: "leads here", elsewhere: "leads elsewhere", missing: "has no address", unknown: "not known" };
const service = (service: Cloud["rules"][number]["services"][number]) =>
  "from" in service ? `${service.kind}/${service.from}${service.to === service.from ? "" : `-${service.to}`}` : service.kind;

type Web = Pick<Way, "certificate">;
/** Until when a certificate is good. */
const until = (certificate: Cloud["ways"][number]["certificate"]) => orDash(certificate ? `until ${moment(certificate.not_after_ms).slice(0, 10)}` : "");
/** The same with who made it. */
const certificate = ({ certificate }: Web) => (certificate ? `of ${certificate.issuer}, until ${moment(certificate.not_after_ms)} UTC` : "none");

export function list(cloud: Cloud, kind: string): Answer {
  const { vm, host, side } = there(cloud);
  switch (kind) {
    case "networks":
      return table(
        ["Name", "Addresses", "Inside", "Outside"],
        cloud.networks.map((one) => [{ text: one.name, to: { kind: "network", id: one.id } }, one.cidr, one.closed ? "closed" : "open", one.outside]),
      );
    case "rules":
      return table(
        ["From", "To", "With what", "What for"],
        cloud.rules.map((rule) => [side(rule.from), side(rule.to), { text: rule.services.map(service).join(", "), to: { kind: "rule", id: rule.id } }, rule.note]),
      );
    case "hosts":
      return table(
        ["Name", "Agent", "Does", "Machines"],
        cloud.hosts.map((one) => [host(one.id), toned(hostState(cloud, one.id)), one.driver, `${cloud.vms.filter((vm) => vm.host === one.id).length}`]),
      );
    case "domains":
      return table(["Name", "What", "DNS", "Certificate"], [
        ...cloud.zones.map((zone): Cell[] => [{ text: zone.name, to: { kind: "zone", id: zone.name } }, "zone", ENTERED[zone.delegation.state], "–"]),
        ...cloud.copies.map(({ zone, hosts }): Cell[] => [
          { text: zone, to: { kind: "zone", id: zone } },
          "zone from elsewhere",
          `at ${hosts.filter(({ serial, expired }) => serial != null && !expired).length} of ${hosts.length} hosts`,
          "–",
        ]),
        ...cloud.ways.map((way): Cell[] => [
          { text: way.name, to: { kind: "way", id: way.name } },
          { ...vm(way.vm), text: `vm.${vm(way.vm).text}` },
          LEADS[way.dns.state],
          until(way.certificate),
        ]),
        ...cloud.redirects.flatMap(({ id, target, web }) =>
          web.map((way): Cell[] => [{ text: way.name, to: { kind: "redirect", id } }, `→ ${target}`, LEADS[way.dns.state], until(way.certificate)]),
        ),
        ...cloud.dynamics.map((one): Cell[] => [{ text: one.name, to: { kind: "dynamic", id: one.id } }, "device that reports", reported(one).says, "–"]),
        ...[cloud.updates].flatMap((place): Cell[][] =>
          place
            ? [[{ text: place.name, to: { kind: "reports", id: place.name } }, "where devices report", { ...host(place.host), text: `host.${host(place.host).text}` }, until(place.certificate)]]
            : [],
        ),
      ]);
    default:
      return table(
        ["Name", "State", "Host", "Size", "Addresses"],
        cloud.vms.map((one) => [
          vm(one.id),
          toned(stateOf(cloud, one)),
          orDash(one.host ? host(one.host) : ""),
          `${one.cpus} CPU, ${one.memory_mib} MiB`,
          orDash(one.interfaces.map(({ address }) => address).join(", ")),
        ]),
      );
  }
}

/** Where a host is, and whether that changes. */
function reached(cloud: Cloud, host: Cloud["hosts"][number]): string {
  const at = addressesOf(cloud, host).join(", ");
  const now = cloud.changing.find((one) => one.host === host.id);
  return now ? `${at} (changes${now.problem ? `: ${now.problem}` : ""})` : at;
}

/** Everything of this name; empty: there is nothing. */
export function show(cloud: Cloud, name: string): Answer {
  const { vm, network, host } = there(cloud);
  const found: Line[][] = [];
  const add = (title: string, to: Selection, fields: [string, Cell][]) =>
    found.push([
      [{ text: title, tone: "strong", to }],
      ...fields.filter(([, value]) => width(pieces(value))).map(([name, value]): Line => [{ text: `  ${name.padEnd(10)} `, tone: "dim" }, ...pieces(value)]),
    ]);
  const said = (state: string, why?: string | null): Piece => ({ ...toned(state), text: why ? `${state}: ${why}` : state });
  const on = (id: string) => joined(cloud.vms.filter((vm) => vm.host === id).map(({ id }) => vm(id)));
  for (const one of cloud.vms.filter((vm) => vm.name === name))
    add(`vm.${name}`, { kind: "vm", id: one.id }, [
      ["state", said(stateOf(cloud, one), why(cloud, one))],
      ["host", one.host ? host(one.host) : "none yet"],
      ["size", `${one.cpus} CPU, ${one.memory_mib} MiB of memory, ${one.disk_gib} GiB of disk`],
      ["system", `${one.system}, ${one.arch}`],
      ["made from", one.recipe ?? ""],
      ["networks", one.interfaces.flatMap((place, at) => [...(at ? [{ text: ", " }] : []), network(place.network), { text: ` ${place.address}` }])],
      ["reached at", joined(one.ways.map(({ name }) => ({ text: name, to: { kind: "way", id: name } })))],
    ]);
  for (const one of cloud.networks.filter((network) => network.name === name))
    add(`network.${name}`, { kind: "network", id: one.id }, [
      ["addresses", one.cidr],
      ["inside", one.closed ? "closed: only what a rule allows" : "open"],
      ["outside", one.outside],
      ["machines", joined(cloud.vms.filter((vm) => vm.interfaces.some(({ network }) => network === one.id)).map(({ id }) => vm(id)))],
    ]);
  for (const one of cloud.hosts.filter((host) => host.name === name))
    add(`host.${name}`, { kind: "host", id: one.id }, [
      ["agent", said(hostState(cloud, one.id), agentOn(cloud, one.id)?.online ? agentOn(cloud, one.id)?.facts?.problem : undefined)],
      ["does", one.driver],
      ["reached at", reached(cloud, one)],
      ["zones", joined(one.zones.map((name) => ({ text: name, to: { kind: "zone", id: name } })))],
      ["machines", on(one.id)],
    ]);
  for (const zone of cloud.zones.filter((zone) => zone.name === name))
    add(`zone ${name}`, { kind: "zone", id: name }, [
      ["servers", [...zone.servers.map(({ name, address }) => `${name} ${address}`), ...zone.foreign.map(({ name }) => name)].join(", ")],
      ["changing", joined(zone.changing.map((id) => ({ ...host(id), text: `host.${host(id).text}` })))],
      ["DS", zone.ds ?? "not yet"],
      ["above", ENTERED[zone.delegation.state]],
      ["problem", zone.delegation.problem ?? ""],
      ["fetched by", cloud.transfers.filter((one) => one.zone === name).map(({ name }) => name).join(", ")],
    ]);
  for (const copy of cloud.copies.filter(({ zone }) => zone === name))
    add(`zone ${name}, managed elsewhere`, { kind: "zone", id: name }, [
      ["fetched from", copy.from.join(", ")],
      [
        "hosts",
        copy.hosts.flatMap((one, at): Piece[] => {
          const serial = one.serial == null ? "nothing yet" : `serial ${one.serial}`;
          const checked = one.checked_ms == null ? "" : `, checked ${moment(one.checked_ms)} UTC`;
          const said = `: ${serial}${checked}${one.expired ? ", too old to answer with" : ""}${one.problem ? ` – ${one.problem}` : ""}`;
          return [...(at ? [{ text: ", " }] : []), host(one.host), { text: said }];
        }),
      ],
      ["keys", copy.keys.map(({ name }) => name).join(", ")],
    ]);
  for (const way of cloud.ways.filter((way) => way.name === name))
    add(`web address ${name}`, { kind: "way", id: name }, [
      ["machine", vm(way.vm)],
      ["through", host(way.host)],
      ["DNS", LEADS[way.dns.state]],
      ["certificate", certificate(way)],
      ["problem", way.problem?.text ?? ""],
    ]);
  for (const { id, target, path, permanent, web } of cloud.redirects)
    for (const way of web.filter((way) => way.name === name))
      add(`redirect ${name}`, { kind: "redirect", id }, [
        ["leads to", target],
        ["path", path ? "goes along" : "is left out"],
        ["lasts", permanent ? "permanent: browsers remember it" : "temporary"],
        ["through", host(way.host)],
        ["DNS", LEADS[way.dns.state]],
        ["certificate", certificate(way)],
        ["problem", way.problem?.text ?? ""],
      ]);
  for (const one of cloud.dynamics.filter((one) => one.name === name))
    add(`device at ${name}`, { kind: "dynamic", id: one.id }, [
      ["IPv4", one.ipv4 ?? "–"],
      ["IPv6", one.ipv6 ?? "–"],
      ["since", one.changed_ms == null ? "–" : `${moment(one.changed_ms)} UTC`],
      ["last report", one.seen_ms == null ? "–" : `${moment(one.seen_ms)} UTC`],
      ["user", one.user],
      ["problem", one.problem ?? ""],
    ]);
  return { lines: found.flatMap((lines, at) => (at ? [[], ...lines] : lines)) };
}

/** Whether one reaches the other, in a sentence. */
export function reaches(cloud: Cloud, from: string, to: string, service: string, said: Reach): Answer {
  const { vm, network, side } = there(cloud);
  const named = (name: string): Piece => {
    const id = cloud.vms.find((vm) => vm.name === name)?.id;
    return id ? vm(id) : { text: name };
  };
  const because = (): Piece[] => {
    const { why } = said;
    switch (why.kind) {
      case "itself":
        return [{ text: "it is the same machine" }];
      case "open_network":
        return [{ text: "both are in " }, network(why.id), { text: ", which is open" }];
      case "rule": {
        const rule = cloud.rules.find(({ id }) => id === why.id);
        const text = rule ? `${side(rule.from).text} → ${side(rule.to).text}` : why.id;
        return [{ text: "the rule " }, { text, ...(rule && { to: { kind: "rule", id: rule.id } }) }, { text: " allows it" }];
      }
      case "no_network":
        return [vm(why.vm), { text: " is in no network" }];
      case "no_rule":
        return [{ text: "no rule allows it" }];
      case "outside":
        return why.id ? [network(why.id), { text: " lets it go outside" }] : [{ text: "it is outside the cloud, and no network is asked" }];
      case "not_outside":
        return [network(why.id), { text: " does not let it go there" }];
    }
  };
  const begin: Piece = said.allowed ? { text: "yes", tone: "good" } : { text: "no", tone: "bad" };
  return { lines: [pieces([begin, { text: ": " }, named(from), { text: " → " }, named(to), { text: `, ${service} – ` }, ...because()])] };
}

/** A text of the program, with the names it writes as `vm.web` leading there, if they are in the plan. */
export function marked(cloud: Cloud, text: string): Line[] {
  const TABLES = { network: cloud.networks, vm: cloud.vms, host: cloud.hosts };
  return text
    .trimEnd()
    .split("\n")
    .map((raw) => {
      const text = raw.replace(/\p{Cc}/gu, "");
      if (text.startsWith("#")) return [{ text, tone: "dim" }];
      const sign = { "+ ": "good", "~ ": "mark", "- ": "bad" }[text.slice(0, 2)] as Tone | undefined;
      const all: Piece[] = sign ? [{ text: text.slice(0, 1), tone: sign }] : [];
      let at = all.length;
      for (const found of text.matchAll(/\b(network|vm|host)\.([a-z0-9][a-z0-9-]*)/g)) {
        const kind = found[1] as keyof typeof TABLES;
        const one = TABLES[kind].find(({ name }) => name === found[2]);
        if (!one) continue;
        all.push({ text: text.slice(at, found.index) }, { text: found[0], to: { kind, id: one.id } });
        at = found.index + found[0].length;
      }
      return [...all, { text: text.slice(at) }].filter(({ text }) => text);
    });
}

const PAIRS = 20;
const SIGNS = { new: "+", changed: "~", removed: "-" };

/** What the program prints of a preview. */
export function preview({ changes, reach, apart = [], pending = [], code = "" }: Pick<Preview, "changes" | "reach"> & Partial<Preview>) {
  const lines = [changes.length ? `${changes.length} ${changes.length === 1 ? "change" : "changes"}` : "Nothing would change."];
  for (const { happens, what, fields, notes } of changes) {
    lines.push("", `${SIGNS[happens]} ${what}`);
    for (const { name, before, after } of fields) {
      const value =
        before != null && after != null ? `${before} → ${after}` : happens === "changed" ? (after != null ? `+ ${after}` : `- ${before}`) : (after ?? before);
      if (value != null) lines.push(`    ${name.padEnd(9)} ${value}`);
    }
    lines.push(...notes.map((note) => `    ! ${note}`));
  }
  for (const [title, which] of [["No longer reached:", "lost"], ["Reached in addition:", "gained"]] as const) {
    const pairs = reach.filter((one) => one[which].length);
    if (!pairs.length) continue;
    lines.push("", title, ...pairs.slice(0, PAIRS).map((one) => `    ${one.from} → ${one.to}: ${one[which].join(", ")}`));
    if (pairs.length > PAIRS) lines.push(`    … and ${pairs.length - PAIRS} more, all of them in JSON`);
  }
  for (const [title, those] of [["Not as planned today, and left as it is:", apart], ["Asked for before, and still on its way:", pending]] as const)
    if (those.length) lines.push("", title, ...those.map(({ what, note }) => `    ${what}: ${note}`));
  if (changes.length && code) lines.push("", `Preview ${code}`);
  return lines.join("\n");
}

export function since({ time_ms, changes, reach }: Since) {
  const when = `since a text was applied, ${moment(time_ms)} UTC`;
  return changes.length ? `Changed ${when}:\n${preview({ changes, reach })}` : `Nothing was changed ${when}.`;
}

export const history = (changes: Change[]) =>
  table(["When (UTC)", "Who", "What", "Of what"], changes.map((one) => [moment(one.time_ms), one.by_name ?? one.by, one.kind.replaceAll("_", " "), one.what]));
