// SPDX-License-Identifier: AGPL-3.0-or-later
// Does what a line asks for, over the API and with the rights of who is signed in: the same as the program of that name does.
import { api, type Cloud, type Preview } from "../api";
import { person } from "../history";
import { sentence } from "../messages";
import { match } from "../zones";
import { openConsole } from "./consoles.svelte";
import { COMMANDS, brief, may, plain, quoted, usage, type Asked } from "./commands";
import { history, list, marked, preview as shown, reaches, show, since, table, there, type Answer, type Cell, type Line, type Piece } from "./output";

/** What did not work, and the line that would. */
export class Failed extends Error {
  constructor(problem: string, readonly meant?: string) {
    super(problem);
  }
}

/** Somebody does not want to wait any longer. */
export class Stopped extends Error {}

export type Io = {
  signal: AbortSignal;
  role: string;
  text: (name: string) => { name: string; text: string };
  /** The code of a preview somebody has seen. */
  previewed: (name: string, code: string) => void;
  say: (answer: Answer) => void;
  /** What is being waited for; empty: nothing. */
  doing: (text: string) => void;
  /** What somebody types; none: they stopped it. */
  ask: (question: string) => Promise<string | null>;
  clear: () => void;
  /** Something was changed: the page shows it. */
  done: () => Promise<void>;
};

type Answered<T> = { data?: T; error?: { error?: string } | undefined; response: Response };

export async function run({ command, args, options }: Asked, io: Io): Promise<void> {
  const { signal } = io;
  const say = (...lines: (string | Piece[])[]) => io.say({ lines: lines.map((line) => (typeof line === "string" ? [{ text: line }] : line)) });
  const bad = (text: string, meant?: string): never => {
    const problem = text.trimEnd();
    throw new Failed(problem.includes("\n") ? problem : sentence(problem), meant);
  };

  async function got<T>(asked: Promise<Answered<T>>, write = false): Promise<T> {
    let answer: Answered<T>;
    try {
      answer = await asked;
    } catch {
      if (signal.aborted) throw new Stopped(write ? "Stopped waiting for the answer. Whether it was done, the history says." : "Stopped.");
      return bad(write ? "the server cannot be reached; whether it was done, the history says" : "the server cannot be reached");
    }
    if (!answer.response.ok) return bad(answer.error?.error || `the server answers ${answer.response.status}`);
    return answer.data as T;
  }
  const cloud = () => got<Cloud>(api.GET("/api/v1/cloud", { signal }));
  const machine = (cloud: Cloud, name: string) => cloud.vms.find((vm) => vm.name === name) ?? bad(`there is no machine ${name} in the plan`);

  if (!may(io.role, command)) return bad(`“${command.name}” needs the role ${command.role}, and yours is ${io.role}`);

  switch (command.name) {
    case "help":
      return help(args[0]);
    case "clear":
      return io.clear();
    case "list":
      return io.say(list(await cloud(), args[0]!));
    case "show": {
      const found = show(await cloud(), args[0]!);
      return found.lines.length ? io.say(found) : bad(`there is no machine, network, host or domain ${args[0]} in the plan`);
    }
    case "start":
    case "stop": {
      const [now, on] = [await cloud(), command.name === "start"];
      const { id, name } = machine(now, args[0]!);
      await got(api.PUT("/api/v1/vms/{id}/power", { params: { path: { id } }, body: { on }, signal }), true);
      say([there(now).vm(id), { text: ` is asked to ${on ? "run" : "stop"}.` }]);
      return void io.done();
    }
    case "console": {
      const now = await cloud();
      const { id, name } = machine(now, args[0]!);
      const { problem, by } = now.consoles.find(({ vm }) => vm === id) ?? {};
      if (problem) return bad(problem);
      if (by) return bad(`the console of ${name} is open already, by ${person(by)}`);
      say([{ text: "The console of " }, there(now).vm(id), { text: " has a tab of its own." }]);
      return openConsole(id);
    }
    case "remove": {
      const now = await cloud();
      const { id, name } = machine(now, args[0]!);
      if (!options["--yes"]) {
        say([there(now).vm(id), { text: " leaves the plan; its host stops it and keeps its disk." }]);
        const typed = await io.ask("Type its name to remove it:");
        if (typed === null) return say("Nothing was changed.");
        if (typed !== name) return bad("that is not its name; nothing was changed");
      }
      // Only as it was seen here: not if somebody has changed it meanwhile.
      const params = { path: { id }, header: match(now.revisions[id]) };
      await got(api.DELETE("/api/v1/vms/{id}", { params, signal } as never) as Promise<Answered<unknown>>, true);
      say(`${name} is out of the plan.`);
      return void io.done();
    }
    case "reach": {
      const [now, [from, to, service]] = [await cloud(), args as [string, string, string]];
      const target = now.vms.find((vm) => vm.name === to)?.id ?? to;
      const query = { from: machine(now, from).id, to: target, service };
      const said = await got(api.GET("/api/v1/reach", { params: { query }, signal }));
      return options["--json"] ? json(said) : io.say(reaches(now, from, to, service, said));
    }
    case "since":
      return io.say({ lines: marked(await cloud(), since(await got(api.GET("/api/v1/description/since", { signal })))) });
    case "history": {
      const limit = Number(options["--limit"] ?? 20);
      return io.say(history(await got(api.GET("/api/v1/history", { params: { query: { limit } }, signal }))));
    }
    case "describe": {
      const accept = options["--json"] ? "application/json" : "application/toml";
      const text = await got(api.GET("/api/v1/description", { headers: { accept }, parseAs: "text", signal }) as Promise<Answered<unknown>>);
      return io.say({ lines: marked(await cloud(), text as string) });
    }
    case "preview": {
      const { code, now } = await look(args[0]!);
      if (options["--json"]) return json(now);
      io.say({ lines: marked(await cloud(), shown(now)) });
      if (now.changes.length) io.previewed(args[0]!, code);
      return;
    }
    case "apply":
      return apply(args[0]!);
    default:
      // The program knows one that this page does not do yet.
      return bad(`${command.name} is for a command line of your own, not for this one`);
  }

  function json(value: unknown) {
    say(...JSON.stringify(value, null, 2).split("\n"));
  }

  function body(name: string) {
    const { text } = io.text(name);
    return {
      headers: { "content-type": name.toLowerCase().endsWith(".json") ? "application/json" : "application/toml" },
      body: text,
      bodySerializer: (text: unknown) => text as string,
    };
  }

  async function look(name: string): Promise<{ code: string; now: Preview }> {
    const { picture: _, ...now } = await got(api.POST("/api/v1/description/preview", { ...body(name), signal }));
    return { code: now.code, now: now as Preview };
  }

  async function apply(name: string) {
    const [remove, start] = [options["--remove"] ?? "", options["--start"] ?? ""];
    const before = await look(name);
    const { changes } = before.now;
    const plan = await cloud();
    const again = start.split(",").filter(Boolean);
    io.say({ lines: marked(plan, [shown(before.now), ...again.map((name) => `vm.${name} is asked again to run.`)].join("\n")) });
    const send = (query: { preview: string; remove: string; start: string }) =>
      got(api.POST("/api/v1/description/apply", { params: { query }, ...body(name), signal }), true);
    if (!changes.length && !again.length) {
      // Applying the same again is no mistake. The server is told all the same: from here on it counts what is changed in another way.
      await send({ preview: before.code, remove: "", start: "" });
    } else {
      const seen = options["--preview"];
      if (seen && seen !== before.code) return bad(`this is not what the preview ${seen} showed: the cloud or the text has changed since`);
      const gone = changes.filter(({ happens, what }) => happens === "removed" && what.startsWith("vm.")).map(({ what }) => what.slice(3));
      const unnamed = gone.filter((name) => !remove.split(",").includes(name));
      if (unnamed.length) {
        const given = Object.entries(options).filter(([name]) => name !== "--remove").map(([name, value]) => ` ${name} ${value}`);
        const all = [...remove.split(",").filter(Boolean), ...unnamed].join(",");
        return bad("machines would be removed – if that is meant, name them", `apply ${quoted(name)} --remove ${all}${given.join("")}`);
      }
      io.previewed(name, before.code);
      if (!seen && (await io.ask('Apply this? Only "yes" does:')) !== "yes") return say("Nothing was changed.");
      await send({ preview: before.code, remove, start });
      say("Applied.");
    }
    void io.done();
    if (options["--wait"]) await settle(name, Number(options["--wait"]), before.now, again);
  }

  /** Waits until no host has anything left to do, and says what did not become as planned since `before`. */
  async function settle(name: string, seconds: number, before: Preview, start: string[]) {
    const [plan, begun] = [await cloud(), Date.now()];
    const noted = (all: Preview["pending"]) => io.say({ lines: marked(plan, all.map(({ what, note }) => `  ${what}: ${note}`).join("\n")) });
    const passed = () => Math.round((Date.now() - begun) / 1000);
    const most = Math.max(1, before.changes.length);
    let said = "";
    let now: Preview;
    for (;;) {
      ({ now } = await look(name).catch((error) => {
        throw signal.aborted ? new Stopped("Stopped waiting. The hosts go on by themselves.") : error;
      }));
      if (JSON.stringify(now.pending) !== said && now.pending.length) noted(now.pending);
      said = JSON.stringify(now.pending);
      if (!now.pending.length || passed() >= seconds) break;
      const left = now.pending.length;
      io.doing(`Waiting for the hosts: ${left} of ${Math.max(most, left)} left, ${passed()} s`);
      await new Promise<void>((go) => {
        const timer = setTimeout(go, 2000);
        signal.addEventListener("abort", () => (clearTimeout(timer), go()), { once: true });
      });
      if (signal.aborted) throw new Stopped("Stopped waiting. The hosts go on by themselves.");
    }
    io.doing("");
    if (now.pending.length) return bad(`not done after ${seconds} seconds; it goes on without this command`);
    // A machine somebody switched by hand before is not this command's failure; a host nobody hears from is.
    const touched = (what: string) => start.some((name) => what === `vm.${name}`) || before.changes.some((change) => change.what === what);
    const known = ({ what, note }: Preview["apart"][number]) => before.apart.some((one) => one.what === what && one.note === note);
    const failed = now.apart.filter((one) => one.what.startsWith("host.") || touched(one.what) || !known(one));
    if (failed.length) {
      noted(failed);
      return bad("this did not become as planned");
    }
    say("Every host has done its part.");
  }

  function help(name?: string) {
    const one = COMMANDS.find((command) => command.name === name);
    if (!one) {
      const rows = COMMANDS.map(({ name, help, ...command }): Cell[] => [
        { text: name, put: name },
        [{ text: brief(help) }, ...(may(io.role, { name, help, ...command }) ? [] : [{ text: ` (${command.role})`, tone: "dim" } as const])],
      ]);
      io.say(table(["Command", "What it does"], rows));
      return io.say({ lines: [[{ text: "help <command> says more. Tab completes, ↑ and Ctrl+R find what was typed before, Ctrl+C stops, Esc and then Tab leads out of here.", tone: "dim" }]] });
    }
    const all = [...one.args, ...one.options];
    const wide = Math.max(0, ...all.map(({ name }) => name.length));
    io.say({
      lines: [
        [{ text: usage(one), tone: "strong" }],
        [{ text: plain(one.help) }],
        ...(one.role === "viewer" ? [] : [[{ text: `For ${one.role === "admin" ? "admins" : "operators and admins"}.`, tone: "dim" } as Piece]]),
        ...all.map((arg): Line => [{ text: `  ${arg.name.padEnd(wide)}  `, tone: "mark" }, { text: plain(arg.help) }]),
      ],
    });
  }
}
