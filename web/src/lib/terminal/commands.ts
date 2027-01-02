// SPDX-License-Identifier: AGPL-3.0-or-later
// The commands of the program, as it describes them itself (api/commands.json), and what a typed line means. What is known here of a
// command is in that file: a new one is completed and explained without a change here, and only its answer has to be written.
import described from "../../../../api/commands.json";
import type { Cloud } from "../api";
import { fuzzy } from "../fuzzy";

type Arg = { name: string; help: string; kind?: string; values?: string[]; required: boolean; several: boolean };
export type Command = { name: string; help: string; role: string; args: Arg[]; options: Arg[]; here?: boolean };

const HELP = { name: "help", help: "Lists the commands, or explains one.", role: "viewer", options: [], here: true };
/** All there are, and three that only a terminal needs. */
export const COMMANDS: Command[] = [
  ...(described as Command[]),
  { ...HELP, args: [{ name: "command", help: "Which one.", kind: "command", required: false, several: false }] },
  {
    name: "console",
    help: "Opens the console of a machine in a tab of its own.",
    role: "admin",
    args: [{ name: "machine", help: "Its name.", kind: "vm", required: true, several: false }],
    options: [],
    here: true,
  },
  { ...HELP, name: "clear", help: "Takes away what stands above.", args: [] },
];
/** What the program does besides, and not here. */
const ELSEWHERE = ["tui", "serve", "login", "logout", "openapi", "commands", "licenses"];

const RANK = ["viewer", "operator", "admin"];
export const may = (role: string, command: Command) => RANK.indexOf(role) >= RANK.indexOf(command.role);

/** The first sentence. */
export const brief = (whole: string) => {
  const help = whole.replace(/ \[.*?\]/, "");
  return plain(/^.*?[.;:](?=\s|$)/.exec(help)?.[0] ?? help).replace(/[.;:]$/, "");
};
/** Without the marks of code, and what only a shell knows. */
export const plain = (help: string) =>
  help
    .replace(/;? ?`-` for the standard input[^.]*/, "")
    .replace(/ Ends with \d.*$/s, "")
    .replaceAll("`", "");

export function usage({ name, args, options }: Command) {
  const all = args.map((arg) => (arg.required ? `<${arg.name}>` : `[${arg.name}]`));
  const more = options.map((option) => `[${option.name}${option.kind ? ` <${option.kind}${option.several ? ",…" : ""}>` : ""}]`);
  return [name, ...all, ...more].join(" ");
}

export type Word = { text: string; from: number; to: number };
/** The words of a line. What has spaces in it, such as the name of a file, stands in quotes. */
export function words(line: string): Word[] {
  return [...line.matchAll(/(?:"[^"]*"?|[^\s"])+/g)].map((found) => ({
    text: found[0].replaceAll('"', ""),
    from: found.index,
    to: found.index + found[0].length,
  }));
}
export const quoted = (text: string) => (/\s/.test(text) ? `"${text}"` : text);

/** Without the name of the program, which goes without saying here. */
export const stripped = (all: Word[]) => (["uflosc", "ufl"].includes(all[0]?.text ?? "") ? all.slice(1) : all);

export type Asked = { command: Command; args: string[]; options: Record<string, string> };
/** What is wrong with a line, and the line as it was probably meant. */
export type Wrong = { problem: string; meant?: string };

/** How many letters are wrong, missing, too many, or two of them swapped. */
function slips(a: string, b: string) {
  const rows = [Array.from({ length: b.length + 1 }, (_, at) => at)];
  for (let i = 1; i <= a.length; i++) {
    const row = [i];
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1] ? 0 : 1;
      let least = Math.min(rows[i - 1]![j]! + 1, row[j - 1]! + 1, rows[i - 1]![j - 1]! + same);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) least = Math.min(least, rows[i - 2]![j - 2]! + 1);
      row.push(least);
    }
    rows.push(row);
  }
  return rows[a.length]![b.length]!;
}

/** What somebody meant: the only one that begins so, else the nearest, else the best that has the letters in their order. */
export function near(typed: string, all: string[]): string | undefined {
  const small = typed.toLowerCase();
  const begins = all.filter((one) => one.toLowerCase().startsWith(small));
  if (small && begins.length === 1) return begins[0];
  const close = all.map((one) => ({ one, far: slips(small, one.toLowerCase()) })).sort((a, b) => a.far - b.far);
  if (close[0] && close[0].far <= (small.length < 4 ? 1 : 2)) return close[0].one;
  const fits = small.length < 2 ? [] : all.flatMap((one) => fuzzy(small, one)?.score ?? []);
  return fits.length ? all.find((one) => fuzzy(small, one)?.score === Math.max(...fits)) : undefined;
}

export const machines = (cloud: Cloud) => cloud.vms.map(({ name }) => name);
/** Everything that can be shown. */
export const names = (cloud: Cloud) => [
  ...new Set([
    ...machines(cloud),
    ...[...cloud.networks, ...cloud.hosts, ...cloud.zones, ...cloud.ways, ...cloud.dynamics].map(({ name }) => name),
    ...cloud.redirects.flatMap(({ names }) => names),
    ...cloud.copies.map(({ zone }) => zone),
  ]),
];

const SERVICE = /^((tcp|udp)\/\d{1,5}|ping)$/;
const ADDRESS = /^\d{1,3}(\.\d{1,3}){3}$/;
const WHAT: Record<string, string> = { vm: "machine", target: "machine", any: "machine, network, host or domain", command: "command", file: "text" };

/** What is wrong with one value, and what was probably meant. */
function check(arg: Arg, value: string, cloud: Cloud, files: string[]): Wrong | undefined {
  const known = { vm: machines(cloud), target: machines(cloud), any: names(cloud), command: COMMANDS.map(({ name }) => name), file: files };
  if (arg.values && !arg.values.includes(value))
    return { problem: `“${value}” cannot be listed, only ${arg.values.join(", ")}.`, meant: near(value, arg.values) };
  if (arg.kind === "number" && !/^\d+$/.test(value)) return { problem: `${arg.name} takes a number, not “${value}”.` };
  if (arg.kind === "service" && !SERVICE.test(value)) {
    const meant = /^\d+$/.test(value) ? `tcp/${value}` : /^(tcp|udp)\W?\d+$/i.test(value) ? value.toLowerCase().replace(/\W?(\d+)$/, "/$1") : undefined;
    return { problem: `“${value}” is no service. They are written like tcp/5432, udp/53 or ping.`, meant };
  }
  const all = known[arg.kind as keyof typeof known];
  if (!all || all.includes(value) || (arg.kind === "target" && ADDRESS.test(value))) return undefined;
  if (arg.kind === "file") return { problem: `There is no text “${value}” here. Drop it into the terminal, or choose it.`, meant: near(value, all) };
  const few = all.length && all.length <= 6 ? ` There ${all.length === 1 ? "is" : "are"}: ${all.join(", ")}.` : "";
  return { problem: `There is no ${WHAT[arg.kind!]} “${value}”${arg.kind === "command" ? "" : " in the plan"}.${few}`, meant: near(value, all) };
}

function once(line: string, cloud: Cloud, files: string[]): Asked | Wrong {
  const [first, ...rest] = stripped(words(line));
  /** The line with one word of it as it was meant. */
  const instead = (word: Word, meant?: string) => meant && line.slice(0, word.from) + quoted(meant) + line.slice(word.to);
  if (!first) return { problem: "" };
  if (ELSEWHERE.includes(first.text)) return { problem: `“${first.text}” is for a command line of your own, not for this one.` };
  const command = COMMANDS.find(({ name }) => name === first.text);
  if (!command) {
    const meant = instead(first, near(first.text, COMMANDS.map(({ name }) => name)));
    return { problem: `There is no command “${first.text}”.`, meant: meant || "help" };
  }
  const asked: Asked = { command, args: [], options: {} };
  const goes = `It goes: ${usage(command)}.`;
  for (let at = 0; at < rest.length; at++) {
    const word = rest[at]!;
    if (word.text === "--help" || word.text === "-h") return { command: COMMANDS.find(({ name }) => name === "help")!, args: [command.name], options: {} };
    if (!word.text.startsWith("-") || word.text === "-") {
      const arg = command.args[asked.args.length];
      if (!arg) return { problem: `“${word.text}” is too much. ${goes}`, meant: (line.slice(0, word.from) + line.slice(word.to)).trim() };
      const wrong = check(arg, word.text, cloud, files);
      if (wrong) return { problem: wrong.problem, meant: instead(word, wrong.meant) };
      asked.args.push(word.text);
      continue;
    }
    const [name = "", given] = word.text.split(/=(.*)/s);
    const option = command.options.find((option) => option.name === name);
    if (!option) {
      const meant = near(name, command.options.map(({ name }) => name));
      return { problem: `${command.name} has no option ${name}. ${goes}`, meant: instead(word, meant && word.text.replace(name, meant)) };
    }
    if (!option.kind) {
      asked.options[name] = "yes";
      continue;
    }
    let value = given;
    const next = rest[at + 1];
    if (value === undefined && next && !next.text.startsWith("-")) [value, at] = [next.text, at + 1];
    // It may stand without a number, as in the program.
    if (value === undefined && name === "--wait") value = "600";
    if (!value) return { problem: `${name} needs ${option.several ? "names, with commas between them" : `a ${option.kind}`}.` };
    for (const one of option.several ? value.split(",") : [value]) {
      const wrong = check(option, one, cloud, files);
      // A machine a text brings is not there before, and one it removes is.
      if (wrong && !(name === "--start")) return { problem: wrong.problem, meant: instead(rest[at]!, wrong.meant && rest[at]!.text.replace(one, wrong.meant)) };
    }
    asked.options[name] = value;
  }
  const missing = command.args.slice(asked.args.length).find(({ required }) => required);
  if (missing) {
    const what = brief(missing.help);
    return { problem: `Still to say: ${what[0]!.toLowerCase()}${what.slice(1)}. ${goes}` };
  }
  return asked;
}

/** What a line asks for, or what is wrong with it – with all of its slips corrected at once, if it can be told what was meant. */
export function read(line: string, cloud: Cloud, files: string[]): Asked | Wrong {
  const first = once(line, cloud, files);
  if (!("problem" in first) || !first.meant) return first;
  let meant = first.meant;
  for (let times = 0; times < 6; times++) {
    const next = once(meant, cloud, files);
    if (!("problem" in next) || !next.meant || next.meant === "help") break;
    meant = next.meant;
  }
  return { ...first, meant };
}
