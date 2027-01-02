<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page with who changed what and when, newest first, as the journal has it. Where things are drawn is left out. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Change, type Cloud, type Selection } from "./api";
  import { about, became, removed, there, who } from "./history";

  let { cloud, select }: { cloud: Cloud; select: (selection: Selection) => void } = $props();

  const AT_ONCE = 100;

  // By their entry: what is read again is there once.
  let entries = $state.raw(new Map<number, Change[]>());
  let end = $state(false);
  let busy = $state(false);
  let asked = $state(false);
  let problem = $state("");
  let search = $state("");
  let person = $state("");

  async function read(before?: number) {
    const { data, error } = await api
      .GET("/api/v1/history", { params: { query: { limit: AT_ONCE, before } } })
      .catch(() => ({ data: undefined, error: { error: "The server cannot be reached." } }));
    problem = error?.error ?? "";
    asked = true;
    if (!data) return false;
    const next = new Map(entries);
    for (const entry of new Set(data.map(({ entry }) => entry))) next.set(entry, data.filter((change) => change.entry === entry));
    entries = next;
    // The first one of all has the number 1.
    if (!data.length || data.at(-1)!.entry <= 1) end = true;
    return true;
  }

  // The latest are read again whenever the cloud was.
  $effect(() => {
    void cloud;
    // Nothing but things that were moved: then what came before.
    untrack(async () => {
      if ((await read()) && !all.length && !end) await earlier();
    });
  });

  const all = $derived(
    [...entries.entries()]
      .sort(([a], [b]) => b - a)
      .map(([entry, changes]) => ({ entry, changes: changes.filter(({ kind }) => kind !== "moved") }))
      .filter(({ changes }) => changes.length),
  );
  const people = $derived([...new Set(all.map(({ changes }) => who(changes[0]!)))].sort((a, b) => a.localeCompare(b)));
  const only = $derived(people.includes(person) ? person : "");
  const shown = $derived.by(() => {
    const words = search.toLowerCase().split(/\s+/).filter(Boolean);
    return all
      .filter(({ changes }) => !only || who(changes[0]!) === only)
      .map(({ entry, changes }) => ({
        entry,
        changes: changes.filter((change) => {
          const text = `${about(change)} ${became(change)} ${change.what} ${who(change)}`.toLowerCase();
          return words.every((word) => text.includes(word));
        }),
      }))
      .filter(({ changes }) => changes.length);
  });
  const named = (days: number) => new Date(Date.now() - days * 86_400_000).toDateString();
  function day(time_ms: number) {
    const time = new Date(time_ms);
    if (time.toDateString() === named(0)) return "Today";
    return time.toDateString() === named(1) ? "Yesterday" : time.toLocaleDateString([], { dateStyle: "medium" });
  }
  const days = $derived.by(() => {
    const days: { day: string; entries: typeof shown }[] = [];
    for (const one of shown) {
      const its = day(one.changes[0]!.time_ms);
      if (days.at(-1)?.day !== its) days.push({ day: its, entries: [] });
      days.at(-1)!.entries.push(one);
    }
    return days;
  });

  /** Until there is something new to see: a whole page may be things that were moved, or hidden by what is searched. */
  async function earlier() {
    busy = true;
    const before = shown.length;
    while (!end && shown.length === before && (await read(Math.min(...entries.keys()))));
    busy = false;
  }
</script>

<div class="history">
  <div class="tools">
    <input
      type="search"
      bind:value={search}
      onkeydown={(event) => event.key === "Escape" && search && (event.stopPropagation(), (search = ""))}
      placeholder="Search"
      aria-label="Search the history"
    />
    {#if people.length > 1}
      <select value={only} onchange={(event) => (person = event.currentTarget.value)} aria-label="Who">
        <option value="">Who: all</option>
        {#each people as one (one)}<option value={one}>{one}</option>{/each}
      </select>
    {/if}
  </div>
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}

  {#each days as { day, entries } (day)}
    <section>
      <h2>{day}</h2>
      <ol>
        {#each entries as { entry, changes } (entry)}
          <li>
            <time datetime={new Date(changes[0]!.time_ms).toISOString()}>{new Date(changes[0]!.time_ms).toLocaleTimeString([], { timeStyle: "short" })}</time>
            <ul>
              {#each changes as change, at (at)}
                {@const to = there(cloud, change)}
                <li class:gone={removed(change)}>
                  <span>{about(change)}</span>
                  {#if to}<button class="link" onclick={() => select(to)}>{change.what}</button>{:else}<strong>{change.what}</strong>{/if}
                  {#if became(change)}<em>{became(change)}</em>{/if}
                </li>
              {/each}
            </ul>
            {#if cloud.me.login || people.length > 1}<small>{who(changes[0]!)}</small>{/if}
          </li>
        {/each}
      </ol>
    </section>
  {:else}
    {#if asked && !busy && !problem}
      <p class="none">{search || only ? "Nothing fits in what is shown so far." : "Nothing was changed yet."}</p>
    {/if}
  {/each}
  {#if asked && !end}<button class="more" onclick={earlier} disabled={busy}>Show earlier</button>{/if}
</div>

<style>
  .history {
    container-type: inline-size;
    display: grid;
    gap: 1.3rem;
    align-content: start;
    overflow-y: auto;
    padding: 1rem;
  }
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
  .tools input {
    flex: 0 1 16rem;
    min-width: 8rem;
  }
  h2 {
    margin: 0 0 0.3rem;
    font-size: 0.95rem;
  }
  h2::first-letter {
    text-transform: none;
  }
  :is(ol, ul) {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  ol > li {
    display: grid;
    grid-template-columns: 4.5rem minmax(0, 1fr) minmax(0, 12rem);
    gap: 0.1rem 0.8rem;
    align-items: baseline;
    padding: 0.4rem 0;
    border-top: 1px solid var(--border);
    overflow-wrap: anywhere;
  }
  time,
  ul span {
    color: var(--muted-text);
  }
  time {
    font-variant-numeric: tabular-nums;
  }
  ul {
    display: grid;
    gap: 0.25rem;
  }
  ul li {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.5rem;
    align-items: baseline;
  }
  ul button {
    font-weight: 600;
  }
  strong {
    font-weight: 600;
  }
  em {
    color: var(--muted-text);
    font-style: normal;
  }
  .gone em {
    color: var(--bad);
  }
  .more {
    justify-self: start;
  }
  .none {
    color: var(--muted-text);
  }
  @container (max-width: 40rem) {
    ol > li {
      grid-template-columns: 4.5rem minmax(0, 1fr);
    }
    ol > li > small {
      grid-column: 2;
    }
  }
</style>
