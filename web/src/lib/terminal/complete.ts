// SPDX-License-Identifier: AGPL-3.0-or-later
// What may stand where the cursor is, best first.
import { stateOf, hostState, type Cloud } from "../api";
import { fuzzy } from "../fuzzy";
import { say } from "../rules";
import { domains } from "../zones";
import { COMMANDS, brief, may, quoted, stripped, usage, words, type Command } from "./commands";

export type Offer = {
  /** What is written into the line. */
  text: string;
  /** What it is, in a few words. */
  help: string;
  /** The letters that were found in it. */
  at: number[];
  /** Nothing to write: a file is chosen for it. */
  choose?: true;
};
export type Offers = {
  /** Where the word begins that is replaced. */
  from: number;
  word: string;
  found: Offer[];
  /** How the command goes. */
  usage: string;
  /** Nothing is missing any more: only who asks sees what else there is. */
  enough: boolean;
};

type Entry = [text: string, help: string, choose?: true];
/** What the terminal knows beside the cloud. */
export type Known = { role: string; files: { name: string; help: string }[]; codes: Record<string, string> };

const MOST = 8;

/** With what a machine may be reached: what the rules between the two name, then what all rules do, then the usual. */
function services(cloud: Cloud, from?: string, to?: string): Entry[] {
  const sides = (name?: string) => {
    const vm = cloud.vms.find((vm) => vm.name === name);
    return vm ? [vm.id, ...vm.interfaces.map(({ network }) => network)] : [];
  };
  const [one, other] = [sides(from), sides(to)];
  const between = cloud.rules.filter((rule) => one.includes(rule.from.id) && other.includes(rule.to.id));
  const named = [...between, ...cloud.rules].flatMap((rule) =>
    rule.services.flatMap((service): Entry[] =>
      "from" in service ? [[`${service.kind}/${service.from}`, `${say(service)}, in a rule`]] : service.kind === "ping" ? [["ping", "in a rule"]] : [],
    ),
  );
  const usual: Entry[] = [["ping", "is it there"], ["tcp/22", "SSH"], ["tcp/80", "HTTP"], ["tcp/443", "HTTPS"], ["tcp/5432", "PostgreSQL"], ["udp/53", "DNS"]];
  return [...named, ...usual].filter(([text], at, all) => all.findIndex(([other]) => other === text) === at);
}

const machines = (cloud: Cloud): Entry[] =>
  cloud.vms.map((vm) => [vm.name, [stateOf(cloud, vm), cloud.hosts.find(({ id }) => id === vm.host)?.name].filter(Boolean).join(" · ")]);

function values(kind: string | undefined, command: Command, before: string[], cloud: Cloud, known: Known): Entry[] {
  switch (kind) {
    case "vm": {
      const all = machines(cloud);
      const state = (name: string) => stateOf(cloud, cloud.vms.find((vm) => vm.name === name)!);
      // What already is so comes last.
      const done = { start: "running", stop: "stopped" }[command.name];
      return done ? all.toSorted(([a], [b]) => Number(state(a) === done) - Number(state(b) === done)) : all;
    }
    case "target":
      return machines(cloud).filter(([name]) => name !== before[0]);
    case "any":
      return [
        ...machines(cloud),
        ...cloud.networks.map(({ name, cidr }): Entry => [name, `network · ${cidr}`]),
        ...cloud.hosts.map(({ id, name }): Entry => [name, `host · ${hostState(cloud, id)}`]),
        ...cloud.zones.map(({ name }): Entry => [name, "zone"]),
        ...cloud.copies.map(({ zone }): Entry => [zone, "zone, managed elsewhere"]),
        ...cloud.ways.map(({ name, vm }): Entry => [name, `web address of ${cloud.vms.find(({ id }) => id === vm)?.name ?? "?"}`]),
        ...cloud.redirects.flatMap(({ names, target }) => names.map((name): Entry => [name, `redirects to ${target}`])),
        ...cloud.dynamics.map(({ name }): Entry => [name, "device that reports"]),
      ];
    case "file":
      return [...known.files.map(({ name, help }): Entry => [name, help]), ["Choose a file …", "TOML or JSON, from this computer", true]];
    case "service":
      return services(cloud, ...before);
    case "code":
      return known.codes[before[0] ?? ""] ? [[known.codes[before[0]!]!, `what the last preview of ${before[0]} showed`]] : [];
    case "command":
      return COMMANDS.map(({ name, help }) => [name, brief(help)]);
    case "number":
      return command.name === "history" ? [["50", "entries"], ["100", "entries"], ["500", "the most there are at once"]] : [["600", "ten minutes"], ["1800", "half an hour"]];
    default:
      return [];
  }
}

/** What is offered for the word that ends where the cursor is. */
export function complete(text: string, cloud: Cloud, known: Known): Offers {
  const all = stripped(words(text));
  // After a space a new word begins, unless quotes are open.
  const fresh = !all.length || (/\s$/.test(text) && all.at(-1)!.to < text.length);
  const last = fresh ? { text: "", from: text.length, to: text.length } : all.pop()!;
  const nothing: Offers = { from: last.from, word: last.text, found: [], usage: "", enough: false };
  const [first, ...rest] = all;
  let entries: Entry[];
  let [from, word] = [last.from, last.text];
  if (!first) entries = COMMANDS.filter((command) => may(known.role, command)).map(({ name, help }) => [name, brief(help)]);
  else {
    const command = COMMANDS.find(({ name }) => name === first.text);
    if (!command) return nothing;
    nothing.usage = usage(command);
    const before: string[] = [];
    const given = new Set<string>();
    let open: Command["options"][number] | undefined;
    for (const { text } of rest) {
      const option = command.options.find(({ name }) => name === text.split("=")[0]);
      if (option) {
        given.add(option.name);
        open = option.kind && !text.includes("=") ? option : undefined;
      } else if (open) open = undefined;
      else before.push(text);
    }
    const equals = /^(--[\w-]+)=/.exec(word);
    const inline = equals && command.options.find(({ name, kind }) => name === equals[1] && kind);
    if (inline) [open, from, word] = [inline, from + equals[0].length, word.slice(equals[0].length)];
    const arg = open ?? (word.startsWith("-") ? undefined : command.args[before.length]);
    if (arg) {
      const entered = arg.several ? word.slice(0, word.lastIndexOf(",") + 1) : "";
      [from, word] = [from + entered.length, word.slice(entered.length)];
      entries = arg.values
        ? arg.values.map((value) => [value, count(value, cloud)])
        : values(arg.kind, command, before, cloud, known).filter(([value]) => !entered.split(",").includes(value));
      nothing.enough = !word && !open && !arg.required;
    } else if (word && !word.startsWith("-")) return nothing;
    else [entries, nothing.enough] = [[], !word];
    // `--wait` goes without a number.
    if (!arg || (open?.name === "--wait" && !word))
      entries.push(...command.options.filter(({ name }) => !given.has(name)).map(({ name, help }): Entry => [name, brief(help)]));
  }
  const found = entries.flatMap(([text, help, choose]) => {
    const fit = word && !choose ? fuzzy(word, text) : { at: [], score: 0 };
    return fit ? [{ text, help, at: fit.at, score: choose ? -1 : fit.score, ...(choose && { choose }) }] : [];
  });
  if (word) found.sort((a, b) => b.score - a.score);
  // A word that is whole needs nothing more.
  if (found.length === 1 && found[0]!.text === word) found.pop();
  return { ...nothing, from, word, found: found.slice(0, MOST) };
}

function count(list: string, cloud: Cloud) {
  const many = { machines: cloud.vms, networks: cloud.networks, rules: cloud.rules, hosts: cloud.hosts }[list]?.length;
  return `${many ?? domains(cloud)} in the plan`;
}

/** The line once an offer is taken, and where the cursor is then. */
export function taken(line: string, cursor: number, { from }: Offers, { text }: Offer) {
  const rest = line.slice(cursor).replace(/^[^\s,]*/, "");
  const begin = line.slice(0, from) + quoted(text);
  const space = rest.startsWith(",") ? "" : " ";
  return { line: begin + space + rest.trimStart(), cursor: begin.length + space.length };
}
