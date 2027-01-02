<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The line of the terminal: completes what is typed, finds what was typed before, and is where a command asks back. -->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { Cloud } from "../api";
  import { fuzzy } from "../fuzzy";
  import { quoted, read } from "./commands";
  import { complete, taken, type Offer, type Offers } from "./complete";
  import { lines } from "./earlier.svelte";
  import { asks, bring, files, type Session } from "./sessions.svelte";

  let { cloud, session, done }: { cloud: Cloud; session: Session; done: () => Promise<void> } = $props();

  const uid = $props.id();
  let input = $state<HTMLInputElement>();
  let chooser = $state<HTMLInputElement>();
  let mark = $state<HTMLElement>();
  let cursor = $state(0);
  /** Which offer is marked, and whether somebody went there themselves. */
  let at = $state(0);
  let moved = $state(false);
  let open = $state(false);
  /** What stood there before the search in what was typed before; none: nobody searches. */
  let searching = $state<string | null>(null);
  /** How far back somebody went with the arrows, and what they had typed. */
  let back = $state(0);
  let typed = "";
  /** After Escape, Tab leads out of the terminal. */
  let out = $state(false);
  /** A space that was not typed: a comma takes its place. */
  let given = false;

  const line = $derived(session.line);
  const offers = $derived.by((): Offers => {
    const none = { from: 0, word: line, found: [], usage: "", enough: false };
    if (session.question) return none;
    if (searching === null) return complete(line.slice(0, cursor), cloud, session.known(cloud));
    const found = lines()
      .toReversed()
      .flatMap((text) => {
        const fit = line.trim() ? fuzzy(line, text) : { at: [], score: 0 };
        return fit ? [{ text, help: "", ...fit }] : [];
      })
      // The latest first, but before all those that have it in one piece.
      .sort((a, b) => Number(b.score >= 100) - Number(a.score >= 100));
    return { ...none, found: found.slice(0, 8) };
  });
  const marked = $derived(Math.min(at, offers.found.length - 1));
  const shows = $derived(open && offers.found.length > 0);

  /** What would follow: a whole line typed before, else the rest of the word. */
  const ghost = $derived.by(() => {
    if (searching !== null || session.question || out || back || cursor < line.length || !line.trim()) return { text: "", whole: false };
    const names = files().map(({ name }) => name);
    const before = moved ? undefined : lines().findLast((one) => one.length > line.length && one.startsWith(line) && !("problem" in read(one, cloud, names)));
    if (before) return { text: before.slice(line.length), whole: true };
    const text = offers.found[marked]?.text ?? "";
    return { text: shows && offers.word && text.startsWith(offers.word) ? text.slice(offers.word.length) : "", whole: false };
  });
  const hint = $derived(
    searching !== null
      ? offers.found.length ? "Enter takes it, Esc goes back" : "Nothing found"
      : out ? "Tab leaves the terminal" : ghost.text ? (ghost.whole ? "→" : "Tab") : "",
  );

  export const focus = () => input?.focus();

  async function write(text: string, to = text.length) {
    session.line = text;
    cursor = to;
    await tick();
    input?.focus();
    input?.setSelectionRange(to, to);
  }

  function shut() {
    [open, moved, at] = [false, false, 0];
  }

  function look() {
    [cursor, at, moved] = [input?.selectionStart ?? line.length, 0, false];
    open = searching !== null || (!!line.trim() && !complete(line.slice(0, cursor), cloud, session.known(cloud)).enough);
  }

  function typing(event: Event) {
    const { data } = event as InputEvent;
    if (data === "," && given && line.endsWith(" ,")) session.line = `${line.slice(0, -2)},`;
    [given, back, out] = [false, 0, false];
    void tick().then(look);
  }

  async function take(offer: Offer | undefined) {
    if (!offer) return;
    if (searching !== null) {
      searching = null;
      shut();
      return write(offer.text);
    }
    if (offer.choose) return chooser?.click();
    const next = taken(line, cursor, offers, offer);
    given = true;
    await write(next.line, next.cursor);
    look();
  }

  async function chosen(file?: File) {
    if (!file) return;
    const problem = await bring(file);
    if (problem) return session.say({ text: problem, tone: "bad" });
    const next = taken(line, cursor, offers, { text: file.name, help: "", at: [] });
    await write(next.line, next.cursor);
    look();
  }

  function search() {
    if (session.question) return;
    if (searching !== null) return void (at = (marked + 1) % Math.max(1, offers.found.length));
    searching = line;
    session.line = "";
    [open, at, out] = [true, 0, false];
    focus();
  }

  function stop() {
    if (searching !== null) void leaveSearch();
    else session.stop();
    shut();
    back = 0;
  }

  function leaveSearch() {
    const before = searching ?? "";
    searching = null;
    shut();
    return write(before);
  }

  function earlier(step: number) {
    const all = lines();
    if (!back) typed = line;
    back = Math.max(0, Math.min(all.length, back + step));
    shut();
    void write(back ? all.at(-back)! : typed);
  }

  function key(event: KeyboardEvent) {
    const { key, ctrlKey, altKey, metaKey, shiftKey } = event;
    if (event.isComposing) return;
    const control = ctrlKey && !altKey && !metaKey && !shiftKey ? key.toLowerCase() : "";
    const was = out;
    if (key !== "Tab" && key !== "Escape") out = false;
    if (control === "c") {
      // What is marked is copied, where these are the keys for that.
      if (input!.selectionStart !== input!.selectionEnd || `${getSelection()}`) return;
      stop();
    } else if (control === "r") search();
    else if (control === "l") session.clear();
    else if (ctrlKey || altKey || metaKey) return;
    else if (key === "Tab") {
      // An empty line, and one after Escape, hold nobody here.
      if (shiftKey || was || (!line.trim() && searching === null)) return shut();
      if (shows || offers.found.length === 1) void take(offers.found[marked]);
      else open = true;
    } else if (key === "Escape") {
      if (searching !== null) void leaveSearch();
      else if (was) return;
      else [out] = [true, shut()];
    } else if (key === "ArrowRight" && ghost.text) {
      if (!ghost.whole) void take(offers.found[marked]);
      else {
        shut();
        void write(line + ghost.text);
      }
    } else if (key === "ArrowUp" || key === "ArrowDown") {
      const up = key === "ArrowUp";
      if (shows && !back) [at, moved] = [(marked + (up ? -1 : 1) + offers.found.length) % offers.found.length, true];
      else if (!session.question && searching === null) earlier(up ? 1 : -1);
    } else if (key === "Enter") {
      if (searching !== null || (shows && moved)) void take(offers.found[marked]);
      else {
        shut();
        back = 0;
        void session.enter(cloud, done);
      }
    } else return;
    event.preventDefault();
    // What it did is not also done to the page.
    event.stopPropagation();
  }

  $effect(() => {
    const { what } = asks;
    if (what !== "earlier" && what !== "focus") return;
    untrack(what === "earlier" ? search : focus);
    asks.what = "";
  });

  /** Beside the word it is about, above the line if there is no room below. */
  const beside = (node: HTMLElement) => {
    void [offers, mark];
    if (!node.matches(":popover-open")) node.showPopover();
    const [word, own] = [(searching === null ? mark : input)!.getBoundingClientRect(), node.getBoundingClientRect()];
    const left = Math.max(8, Math.min(word.left - 10, innerWidth - own.width - 8));
    const top = word.bottom + own.height + 12 < innerHeight ? word.bottom + 6 : Math.max(8, word.top - own.height - 6);
    [node.style.left, node.style.top] = [`${left}px`, `${top}px`];
  };
</script>

<svelte:window onresize={shut} />

<div class="line">
  <label for="{uid}-in">{searching === null ? session.question || "uflosc ›" : "find ›"}</label>
  <div class="in">
    <div class="ghost" aria-hidden="true">
      <span class="typed">{line.slice(0, offers.from)}</span><span class="typed" bind:this={mark}>{line.slice(offers.from) || "\u200b"}</span><span>{ghost.text}</span>
    </div>
    <input
      bind:this={input}
      id="{uid}-in"
      role="combobox"
      aria-expanded={shows}
      aria-controls={shows ? `${uid}-offers` : undefined}
      aria-activedescendant={shows ? `${uid}-${marked}` : undefined}
      aria-autocomplete="both"
      aria-keyshortcuts="Control+R Control+C Control+L"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      enterkeyhint="send"
      bind:value={session.line}
      oninput={typing}
      onkeydown={key}
      onclick={() => (look(), (out = false))}
      onblur={() => (shut(), (out = false))}
    />
  </div>
  {#if hint}<span class="hint">{hint}</span>{/if}
  <input
    bind:this={chooser}
    type="file"
    accept=".toml,.json"
    hidden
    onchange={(event) => (chosen(event.currentTarget.files?.[0]), (event.currentTarget.value = ""))}
  />
</div>

{#if shows}
  <div class="offers" popover="manual" {@attach beside}>
    <div id="{uid}-offers" role="listbox" aria-label={searching === null ? "What may stand here" : "Typed before"}>
      {#each offers.found as offer, nth (offer.text)}
        <!-- The keyboard has the line for it. Pressed, not clicked: the line keeps the focus. -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          id="{uid}-{nth}"
          role="option"
          tabindex="-1"
          aria-selected={nth === marked}
          onpointerdown={(event) => event.preventDefault()}
          onclick={() => take(offer)}
        >
          <code>{#each offer.text as letter, place (place)}{#if offer.at.includes(place)}<b>{letter}</b>{:else}{letter}{/if}{/each}</code>
          <small>{offer.help}</small>
        </div>
      {/each}
    </div>
    {#if offers.usage}<p>{offers.usage}</p>{/if}
  </div>
{/if}

<style>
  .line {
    display: flex;
    gap: 0.6rem;
    align-items: baseline;
  }
  label {
    display: block;
    flex: none;
    max-width: 60%;
    color: var(--accent);
    font-weight: 600;
  }
  .in {
    position: relative;
    flex: 1;
    min-width: 6rem;
  }
  input:not([type="file"]),
  .ghost {
    box-sizing: border-box;
    width: 100%;
    min-height: 1.7rem;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: none;
    font: inherit;
    line-height: 1.7rem;
  }
  input:focus-visible {
    outline: 0;
  }
  .ghost {
    position: absolute;
    inset: 0;
    overflow: hidden;
    color: var(--muted-text);
    pointer-events: none;
    white-space: pre;
  }
  .typed {
    color: transparent;
  }
  .hint {
    flex: none;
    color: var(--muted-text);
    font-family: system-ui, sans-serif;
  }
  .offers {
    position: fixed;
    inset: auto;
    box-sizing: border-box;
    width: max-content;
    max-width: min(44rem, calc(100vw - 1rem));
    max-height: 60vh;
    margin: 0;
    overflow-y: auto;
    padding: 0.3rem;
    border: 1px solid var(--field);
    border-radius: 6px;
    background: var(--surface);
    color: var(--fg);
  }
  [role="option"] {
    display: grid;
    grid-template-columns: minmax(7rem, auto) 1fr;
    gap: 1rem;
    align-items: baseline;
    padding: 0.28rem 0.6rem;
    border-radius: 3px;
    cursor: pointer;
  }
  [role="option"]:hover {
    background: var(--hover);
  }
  [aria-selected="true"],
  [aria-selected="true"]:hover {
    background: var(--tint);
    box-shadow: inset 2px 0 var(--accent);
  }
  code {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  code b {
    color: var(--accent);
  }
  small {
    font-family: system-ui, sans-serif;
    overflow: hidden;
    text-align: end;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .offers p {
    margin-top: 0.3rem;
    padding: 0.4rem 0.6rem 0.2rem;
    border-top: 1px solid var(--border);
    color: var(--muted-text);
    font-family: ui-monospace, monospace;
    font-size: 0.75rem;
  }
  @media (max-width: 900px) {
    .line {
      font-size: 16px;
    }
    .hint {
      display: none;
    }
    [role="option"] {
      min-height: 2.2rem;
      align-items: center;
    }
  }
</style>
