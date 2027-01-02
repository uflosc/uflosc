// SPDX-License-Identifier: AGPL-3.0-or-later
// What somebody typed and did not save: the forms on the page hold it, and whoever leads away from them asks first.
import { tick, untrack } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import { talking } from "./terminal/consoles.svelte";

export type Draft = {
  /** What is being changed, as people call it. */
  name: () => string;
  changed: () => boolean;
  /** Saves it; false: it could not be, and the form says why. */
  save: () => Promise<boolean>;
  /** Back to what is saved. */
  undo: () => void;
};

type Question = {
  /** Something typed in a form would be lost, or a shell in a machine be left behind. */
  about: "changes" | "consoles";
  name: string;
  answer: (go: boolean) => void;
};

const held = new SvelteSet<Draft>();
let asked = $state.raw<Question | null>(null);

const open = () => [...held].filter((draft) => draft.changed());

/** Whether something typed would be lost. */
export const unsaved = () => open().length > 0;

/** What is typed and not saved, as people call it. */
export const unsavedName = () => open()[0]?.name();

/** The question that is open (Leave.svelte shows it). */
export const question = () => asked;

/** A form holds its draft as long as it is there: `$effect(() => hold(draft))`. */
export function hold(draft: Draft) {
  held.add(draft);
  return () => void held.delete(draft);
}

/** Whether it is fine to lead away from the forms: at once if nothing is unsaved, else as somebody answers. */
export function leave(): Promise<boolean> {
  const [first] = open();
  return first ? ask("changes", first.name()) : Promise.resolve(true);
}

/** Whether it is fine to sign out while consoles of these machines are open. */
export const leaveConsoles = (names: string[]) => ask("consoles", names.join(", "));

function ask(about: Question["about"], name: string): Promise<boolean> {
  // A second way out while the question is open answers the first: stay.
  asked?.answer(false);
  return new Promise((resolve) => {
    asked = {
      about,
      name,
      answer: (go) => {
        asked = null;
        resolve(go);
      },
    };
  });
}

/** The question is no longer one: what it was about is gone. */
export const unask = () => asked?.answer(false);

export async function saveAndLeave() {
  const mine = asked;
  // The question goes first: behind it, a form could not lead to what is wrong in it.
  asked = null;
  await tick();
  for (const draft of open()) if (!(await draft.save())) return mine?.answer(false);
  mine?.answer(true);
}

export function throwAway() {
  for (const draft of open()) draft.undo();
  asked?.answer(true);
}

// Closing or reloading the page: the browser asks in its own words.
addEventListener("beforeunload", (event) => {
  if (unsaved() || talking().length) event.preventDefault();
});

/** To the first field of a form that is wrong, once what it says is there; what it is in may open first. */
export async function toWrong(form: HTMLElement | undefined) {
  await tick();
  await tick();
  form?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
}

export type Answer = { data?: unknown; error?: { error: string; field?: string | null } | undefined; response: Response };

/** The draft of one thing and what goes on with it. Made while its component is. */
export class Form<T extends object> {
  draft = $state() as T;
  busy = $state(false);
  /** What the server said against it. */
  problem = $state("");
  /** The field that is about, as the server calls it. */
  #about = $state("");
  /** The revision of the thing when its draft was taken, for `If-Match`. */
  revision: string | undefined;
  #kept = $state("");
  #read: () => T | undefined;
  #seen: (() => string | undefined) | undefined;
  changed = $derived(JSON.stringify(this.draft) !== this.#kept);

  /** `read` says how the thing is saved, nothing if it is not there; for something new, `first` is what it starts with. */
  constructor(name: () => string, read: () => T | undefined, first: () => T, save: () => Promise<boolean>, revision?: () => string | undefined) {
    this.#read = read;
    this.#seen = revision;
    this.#take(untrack(() => read() ?? first()));
    $effect(() => hold({ name, save, changed: () => this.changed, undo: () => this.undo() }));
    // Somebody else may change it: that shows as long as nothing is typed here.
    $effect(() => {
      const now = read();
      const seen = revision?.();
      untrack(() => {
        if (now && !this.changed && JSON.stringify(now) !== this.#kept) this.#take(now);
        if (!this.changed) this.revision = seen;
      });
    });
  }

  #take(saved: T) {
    this.#kept = JSON.stringify(saved);
    this.draft = saved;
  }

  /** What the server said against a field, or a part of it. */
  at(field: string) {
    return this.#about === field || this.#about.startsWith(`${field}.`) ? this.problem : undefined;
  }

  /** What it said that stands at none of these fields. */
  besides(...fields: string[]) {
    return fields.some((field) => this.at(field)) ? "" : this.problem;
  }

  undo() {
    this.problem = "";
    // As it is saved now: somebody else may have changed it meanwhile, or a part of this was saved before the rest was refused.
    const now = this.#read();
    this.#take(now ?? JSON.parse(this.#kept));
    if (now) this.revision = this.#seen?.();
  }

  /** What is typed is saved. */
  settle() {
    this.#kept = JSON.stringify(this.draft);
  }

  /** Asks the server; nothing: it was refused or not reached, and `problem` says so. */
  async attempt<A extends Answer>(action: () => Promise<A>): Promise<A | undefined> {
    this.busy = true;
    this.problem = this.#about = "";
    try {
      const answer = await action();
      if (answer.response.ok) return answer;
      this.#about = answer.error?.field ?? "";
      this.problem = answer.error?.error ?? `The server answered ${answer.response.status}.`;
    } catch {
      this.problem = "The server cannot be reached.";
    } finally {
      this.busy = false;
    }
    return undefined;
  }
}
