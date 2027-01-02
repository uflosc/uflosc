<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The commands of the program `uflosc` in the browser: with the rights of who is signed in, and nothing else than what the API does. -->
<script lang="ts">
  import { tick } from "svelte";
  import type { Cloud, Selection } from "../api";
  import Icon from "../Icon.svelte";
  import { pageOf } from "../view.svelte";
  import type { Line } from "./output";
  import Console from "./Console.svelte";
  import { consoles, inFront, look } from "./consoles.svelte";
  import Prompt from "./Prompt.svelte";
  import { asks, bring, end, front, session, sessions } from "./sessions.svelte";

  let { cloud, select, done }: { cloud: Cloud; select: (selection: Selection) => void; done: () => Promise<void> } = $props();

  const now = $derived(session());
  /** The console in front of it. */
  const machine = $derived(inFront());
  const several = $derived(sessions().length + consoles().length > 1);
  const nameOf = (vm: string) => cloud.vms.find(({ id }) => id === vm)?.name ?? "removed";
  let output = $state<HTMLElement>();
  let prompt = $state<ReturnType<typeof Prompt>>();
  let field = $state<HTMLInputElement>();
  let says = $state("");

  // What is new is in sight.
  $effect(() => {
    void [now.blocks, now.doing, now.question];
    if (output) output.scrollTop = output.scrollHeight;
  });

  // ---- find in what stands there ----
  let finding = $state(false);
  let sought = $state("");
  let hit = $state(0);
  let hits = $state.raw<Range[]>([]);

  /** Where the letters are: in one line, also across the parts it is made of. */
  function ranges(text: string) {
    const small = text.toLowerCase();
    const found: Range[] = [];
    for (const line of small ? (output?.querySelectorAll(".said") ?? []) : []) {
      const walker = document.createTreeWalker(line, NodeFilter.SHOW_TEXT);
      const parts: { node: Text; from: number }[] = [];
      let whole = "";
      for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
        parts.push({ node, from: whole.length });
        whole += node.data.toLowerCase();
      }
      for (let at = whole.indexOf(small); at >= 0; at = whole.indexOf(small, at + small.length)) {
        const [begin, last] = [parts.findLast(({ from }) => from <= at)!, parts.findLast(({ from }) => from < at + small.length)!];
        const range = new Range();
        range.setStart(begin.node, at - begin.from);
        range.setEnd(last.node, Math.min(last.node.length, at + small.length - last.from));
        found.push(range);
      }
    }
    return found;
  }

  $effect(() => {
    void now.blocks;
    const found = finding ? ranges(sought) : [];
    // The last one first: it is the nearest.
    [hits, hit] = [found, Math.max(0, found.length - 1)];
  });

  $effect(() => {
    const one = hits[hit];
    if ("highlights" in CSS) {
      CSS.highlights.set("found", new Highlight(...hits));
      CSS.highlights.set("found-now", new Highlight(...(one ? [one] : [])));
    }
    one?.startContainer.parentElement?.scrollIntoView({ block: "nearest" });
    return () => {
      if (!("highlights" in CSS)) return;
      CSS.highlights.delete("found");
      CSS.highlights.delete("found-now");
    };
  });

  const step = (by: number) => hits.length && (hit = (hit + by + hits.length) % hits.length);

  function leaveFind() {
    [finding, sought] = [false, ""];
    prompt?.focus();
  }

  function seek(event: KeyboardEvent) {
    if (event.key === "Enter") step(event.shiftKey ? 1 : -1);
    else if (event.key === "Escape") leaveFind();
    else return;
    event.preventDefault();
    event.stopPropagation();
  }

  async function copy() {
    const text = machine?.text ?? now.blocks
      .map(({ prompt, lines }) => (prompt ? `${prompt} ` : "") + lines.map((line) => line.map(({ text }) => text).join("").trimEnd()).join("\n"))
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      says = "Copied.";
    } catch {
      // Without HTTPS the browser does not let the page do it: then it is marked, and the keyboard copies.
      if (output) getSelection()?.selectAllChildren(output.querySelector(".all")!);
      says = output ? "Marked: the keyboard copies it." : "Mark it, and copy it with the keyboard.";
    }
    setTimeout(() => (says = ""), 2500);
  }

  $effect(() => {
    const { what } = asks;
    if (machine && what && what !== "copy") {
      asks.what = "";
      return machine.focus();
    }
    if (what !== "find" && what !== "copy") return;
    asks.what = "";
    if (what === "copy") void copy();
    else if (finding) leaveFind();
    else {
      finding = true;
      void tick().then(() => field?.focus());
    }
  });

  // ---- texts somebody brings along ----
  async function dropped(event: DragEvent) {
    const all = [...(event.dataTransfer?.files ?? [])];
    if (!all.length) return;
    // Never opens the file in place of the page, and no comparison either.
    event.preventDefault();
    const into = now;
    for (const file of all) {
      const problem = await bring(file);
      if (problem) into.say({ text: problem, tone: "bad" });
      else into.say({ text: `${file.name} can be used here now.`, tone: "dim" });
    }
    const [{ name }] = all as [File];
    const word = /\s/.test(name) ? `"${name}"` : name;
    into.line = into.line.trim() ? `${into.line.trimEnd()} ${word} ` : `preview ${word}`;
    prompt?.focus();
  }

  function keys(event: KeyboardEvent) {
    const { key, ctrlKey, metaKey, altKey, shiftKey } = event;
    if (altKey || shiftKey) return;
    // Not the page again, wherever in the terminal one is.
    if (ctrlKey && !metaKey && key.toLowerCase() === "r") {
      event.preventDefault();
      asks.what = "earlier";
    } else if ((ctrlKey || metaKey) && key.toLowerCase() === "f") {
      event.preventDefault();
      if (!finding) asks.what = "find";
      else field?.focus();
    }
  }

  /** A click beside everything leads into the line – unless it marked something. */
  function into(event: MouseEvent) {
    if (!(event.target as Element).closest("a, button, input") && `${getSelection()}` === "") prompt?.focus();
  }

  function put(line: string) {
    now.line = line;
    prompt?.focus();
  }
</script>

{#snippet pieces(line: Line)}
  {#each line as { text, tone, to, put: command }, at (at)}{#if to}<a
        class={tone}
        href="#{pageOf(to.kind)}"
        draggable="false"
        onclick={(event) => (event.preventDefault(), select(to))}>{text}</a
      >{:else if command}<button type="button" class="link {tone}" onclick={() => put(command)}>{text}</button>{:else}<span class={tone}>{text}</span>{/if}{/each}
{/snippet}

<!-- The keys are those of the line; the click is for the pointer alone. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
  class="terminal"
  class:several
  onkeydown={keys}
  onclick={into}
  ondragover={(event) => event.dataTransfer?.types.includes("Files") && event.preventDefault()}
  ondrop={dropped}
>
  {#if machine}
    {#key machine}<Console {cloud} it={machine} {select} />{/key}
  {:else}
    <div class="screen">
      {#if finding}
        <search>
          <input
            bind:this={field}
            bind:value={sought}
            aria-label="Find in the output"
            placeholder="Find in the output"
            autocomplete="off"
            spellcheck="false"
            onkeydown={seek}
          />
          <span role="status">{sought ? (hits.length ? `${hits.length - hit} of ${hits.length}` : "Nothing found") : ""}</span>
          <button type="button" onclick={() => step(-1)} disabled={hits.length < 2} aria-label="Further up" title="Further up (Enter)">↑</button>
          <button type="button" onclick={() => step(1)} disabled={hits.length < 2} aria-label="Further down" title="Further down (Shift+Enter)">↓</button>
          <button type="button" class="sign" onclick={leaveFind} aria-label="Close the search" title="Close"><Icon sign="close" /></button>
        </search>
      {/if}
      <div class="output" bind:this={output}>
        <div class="all" role="log" aria-label="Output">
          {#if !now.blocks.length}
            <p class="dim">
              The commands of uflosc, with your rights: {cloud.me.role}. <button type="button" class="link" onclick={() => put("help")}>help</button> lists them.
            </p>
          {/if}
          {#each now.blocks as { id, prompt: before, lines, table } (id)}
            <div class="block" class:table class:typed={before}>
              {#each lines as line, at (at)}<div class="said">{#if before && !at}<span class="before">{before}{" "}</span>{/if}{@render pieces(line)}{#if !line.length}<br />{/if}</div>{/each}
            </div>
          {/each}
        </div>
        {#if now.busy && !now.question}
          <p class="doing">
            <span class="dot working"></span><span role="status">{now.doing || "Waiting for the answer"}</span>
            <button type="button" class="link" onclick={() => now.stop()}>Stop</button><small>Ctrl+C</small>
          </p>
        {/if}
        {#key now}<Prompt bind:this={prompt} {cloud} session={now} {done} />{/key}
      </div>
    </div>
  {/if}
  {#if several}
    <ul aria-label="Terminals">
      {#each sessions() as one (one.id)}
        {@const here = one === now && !machine}
        <li class:now={here}>
          <button type="button" aria-current={here ? "true" : undefined} onclick={() => (front(one), (asks.what = "focus"))}>
            <Icon sign="terminal" /><span>{one.name}</span>{#if one.busy}<span class="dot working" title="Waits for something"></span>{/if}
          </button>
          <button type="button" class="sign" aria-label="Close {one.name}" title="Close" onclick={() => (end(one), (asks.what = "focus"))}><Icon sign="close" /></button>
        </li>
      {/each}
      {#each consoles() as one (one.vm)}
        {@const name = nameOf(one.vm)}
        <li class:now={one === machine}>
          <button type="button" aria-current={one === machine ? "true" : undefined} aria-label="Console of {name}" onclick={() => (look(one), one.focus())}>
            <Icon sign="machines" /><span>{name}</span>{#if one.state === "closed"}<span class="dot" title="Not connected"></span>{/if}
          </button>
          <button type="button" class="sign" aria-label="Close the console of {name}" title="Close" onclick={() => one.close("end")}><Icon sign="close" /></button>
        </li>
      {/each}
    </ul>
  {/if}
  <span class="unseen" role="status">{says}</span>
  {#if says}<span class="says" aria-hidden="true">{says}</span>{/if}
</div>

<style>
  .terminal {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    flex: 1;
    min-height: 0;
  }
  .several {
    grid-template-columns: minmax(0, 1fr) 10rem;
  }
  .screen {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .output {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0.5rem 0.9rem 0.7rem;
    font-family: ui-monospace, monospace;
    font-size: 0.8rem;
    line-height: 1.5;
    cursor: text;
  }
  .block {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .table {
    overflow-x: auto;
    white-space: pre;
    overflow-wrap: normal;
  }
  .typed:not(:first-child) {
    margin-top: 0.6rem;
  }
  .before {
    color: var(--accent);
  }
  a {
    color: inherit;
    text-decoration-color: var(--muted);
    text-underline-offset: 3px;
  }
  a:hover {
    text-decoration-color: currentColor;
  }
  .output .link {
    display: inline;
    font: inherit;
    user-select: text;
  }
  .dim {
    color: var(--muted-text);
  }
  .good {
    color: var(--good);
  }
  .bad {
    color: var(--bad);
  }
  .mark {
    color: var(--accent);
  }
  .strong {
    font-weight: 600;
  }
  .doing {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    padding-top: 0.2rem;
    /* A quick answer needs no word about it. */
    animation: late 0.4s step-end;
  }
  @keyframes late {
    from {
      visibility: hidden;
    }
  }
  search {
    display: flex;
    flex: none;
    gap: 0.3rem;
    align-items: center;
    padding: 0.3rem 0.5rem 0.3rem 0.9rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  search input {
    flex: 0 1 18rem;
    min-width: 0;
    background: var(--bg);
  }
  search span {
    flex: 1;
    color: var(--muted-text);
    white-space: nowrap;
  }
  ul {
    margin: 0;
    overflow-y: auto;
    padding: 0.3rem;
    border-left: 1px solid var(--border);
    background: var(--surface);
    list-style: none;
  }
  li {
    display: flex;
    border-radius: 3px;
  }
  li:hover {
    background: var(--hover);
  }
  li.now {
    background: var(--tint);
    box-shadow: inset 2px 0 var(--accent);
  }
  li > button:first-child {
    display: flex;
    flex: 1;
    gap: 0.5rem;
    align-items: center;
    min-width: 0;
    border: 0;
    text-align: start;
    white-space: nowrap;
  }
  li span:not(.dot) {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .says {
    position: absolute;
    top: 0.5rem;
    right: 0.9rem;
    padding: 0.3rem 0.7rem;
    border: 1px solid var(--field);
    border-radius: 4px;
    background: var(--surface);
  }
  @media (max-width: 900px) {
    .several {
      grid-template: auto minmax(0, 1fr) / minmax(0, 1fr);
    }
    ul {
      display: flex;
      grid-row: 1;
      gap: 0.3rem;
      overflow-x: auto;
      border: 0;
      border-bottom: 1px solid var(--border);
    }
    small {
      display: none;
    }
  }
</style>
