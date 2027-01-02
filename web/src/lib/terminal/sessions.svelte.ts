// SPDX-License-Identifier: AGPL-3.0-or-later
// The tabs of the terminal, with what stands in them, and the texts somebody brought along. They last until the page is left or the
// login ends, also while the bar is closed.
import type { Cloud } from "../api";
import { read } from "./commands";
import { endConsoles, look } from "./consoles.svelte";
import type { Known } from "./complete";
import { remember } from "./earlier.svelte";
import type { Answer, Line, Piece } from "./output";
import { Failed, Stopped, run } from "./run";

export type Block = Answer & {
  id: number;
  /** Before it, where somebody typed it. */
  prompt?: string;
};
/** No cloud says that much. */
const MAX = 1024 * 1024;
/** What is further up is gone: nobody reads it, and the page stays quick. */
const BLOCKS = 400;

export type Text = { name: string; text: string; help: string };
let texts = $state.raw<Text[]>([]);
export const files = () => texts;

/** Takes a text along, as it is now; says why not. */
export async function bring(file: File): Promise<string> {
  if (file.size > MAX) return `${file.name} is too big for the text of a cloud.`;
  try {
    const text = await file.text();
    const help = `as it was at ${new Date().toLocaleTimeString([], { timeStyle: "short" })}`;
    texts = [{ name: file.name, text, help }, ...texts.filter(({ name }) => name !== file.name)];
    return "";
  } catch {
    return `${file.name} cannot be read.`;
  }
}

let blocks = 0;
let count = 0;

export class Session {
  readonly id = ++count;
  blocks = $state.raw<Block[]>([]);
  /** What is being typed: it stays while the bar is closed. */
  line = $state("");
  /** What is being asked; what is typed then is the answer. */
  question = $state("");
  /** What is being waited for. */
  doing = $state("");
  /** The codes of the previews shown, by the name of the text. */
  codes: Record<string, string> = {};
  busy = $state(false);
  #answer?: ((typed: string | null) => void) | undefined;
  #stop?: AbortController | undefined;

  constructor(readonly nth: number) {}

  get name() {
    return this.nth === 1 ? "uflosc" : `uflosc ${this.nth}`;
  }

  known(cloud: Cloud): Known {
    return { role: cloud.me.role, files: texts, codes: this.codes };
  }

  #add(block: Omit<Block, "id">) {
    this.blocks = [...this.blocks, { ...block, id: ++blocks }].slice(-BLOCKS);
  }

  say(...pieces: Piece[]) {
    this.#add({ lines: [pieces] });
  }

  clear() {
    this.blocks = [];
  }

  /** Enter: the answer to what was asked, or the next command. */
  async enter(cloud: Cloud, done: () => Promise<void>) {
    const line = this.line.trim();
    if (this.question) {
      this.#add({ prompt: this.question, lines: [[{ text: line }]] });
      this.line = "";
      return this.#answer?.(line);
    }
    // What is waited for goes on, and what is typed meanwhile stays.
    if (this.busy || !line) return;
    this.line = "";
    remember(line);
    this.#add({ prompt: "uflosc ›", lines: [[{ text: line, tone: "strong" }]] });
    const asked = read(line, cloud, texts.map(({ name }) => name));
    if ("problem" in asked) return this.#wrong(asked.problem, asked.meant);
    const stop = (this.#stop = new AbortController());
    this.busy = true;
    try {
      await run(asked, {
        signal: stop.signal,
        role: cloud.me.role,
        text: (name) => texts.find((text) => text.name === name)!,
        previewed: (name, code) => (this.codes[name] = code),
        say: (answer) => this.#add(answer),
        doing: (text) => (this.doing = text),
        ask: (question) => this.#ask(question),
        clear: () => this.clear(),
        done,
      });
    } catch (error) {
      if (error instanceof Stopped) this.say({ text: error.message, tone: "dim" });
      else this.#wrong(error instanceof Error ? error.message : `${error}`, error instanceof Failed ? error.meant : undefined);
    }
    // A tab closed meanwhile, or stopped and used again, is not touched.
    if (this.#stop === stop) [this.#stop, this.busy, this.doing, this.question] = [undefined, false, "", ""];
  }

  #ask(question: string) {
    this.question = question;
    return new Promise<string | null>((answer) => {
      this.#answer = (typed) => {
        [this.#answer, this.question] = [undefined, ""];
        answer(typed);
      };
    });
  }

  #wrong(problem: string, meant?: string) {
    // The place of a mistake in a text is pointed at from the line below.
    const lines: Line[] = problem.split("\n").map((text) => [{ text, tone: "bad" }]);
    if (meant) lines.at(-1)!.push({ text: " Did you mean " }, { text: meant, put: meant }, { text: "?" });
    this.#add({ lines });
  }

  /** Ctrl+C. */
  stop() {
    if (this.question) this.#add({ prompt: this.question, lines: [[{ text: `${this.line}^C`, tone: "dim" }]] });
    else if (!this.busy && this.line) this.#add({ prompt: "uflosc ›", lines: [[{ text: `${this.line}^C`, tone: "dim" }]] });
    if (!this.busy || this.question) this.line = "";
    if (this.#answer) this.#answer(null);
    else this.#stop?.abort();
  }
}

const only = new Session(1);
let all = $state.raw([only]);
let current = $state.raw(only);

export const sessions = () => all;
/** The tab in front; there is always one. */
export const session = () => current;

export function begin() {
  // One above the highest there is, so that no two are called the same.
  current = new Session(Math.max(0, ...all.map(({ nth }) => nth)) + 1);
  all = [...all, current];
  look(null);
}

export function front(one: Session) {
  current = one;
  look(null);
}

export function end(one: Session) {
  one.stop();
  const at = all.indexOf(one);
  all = all.filter((other) => other !== one);
  if (!all.length) begin();
  else if (current === one) current = all[Math.max(0, at - 1)]!;
}

/** Nothing of one login is there for the next. */
export function endAll() {
  for (const one of all) one.stop();
  [all, texts] = [[], []];
  endConsoles();
  begin();
}

/** What a button of the head asks of the terminal below it. */
export const asks = $state({ what: "" as "" | "find" | "earlier" | "copy" | "focus" });
