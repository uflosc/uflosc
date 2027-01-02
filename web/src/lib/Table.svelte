<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A list of things: searched, filtered, sorted by any column, and one selected. Where there is little room, a thing says the
     most important under its name instead of in columns. -->
<script lang="ts" module>
  import type { Snippet } from "svelte";

  export type Column<T> = {
    key: string;
    label: string;
    /** What it is sorted by and found with. */
    value: (row: T) => string | number;
    /** What it is sorted by, if not by that. */
    by?: (row: T) => string;
    /** How it is shown, if not as that. */
    cell?: Snippet<[T]>;
    /** Stays where there is little room. */
    stays?: boolean;
  };

  type Kept = { search: string; only: string; by: string; down: boolean };
  // How each list was left, as long as the page is open.
  const kept = $state<Record<string, Kept>>({});
</script>

<script lang="ts" generics="T extends { id: string }">
  let {
    name,
    label,
    rows,
    columns,
    sub,
    says = false,
    below,
    filter,
    selected,
    select,
    empty,
  }: {
    /** Of the list, to find it as it was left. */
    name: string;
    /** What is in it. */
    label: string;
    rows: T[];
    /** The first says what a thing is called. */
    columns: Column<T>[];
    /** Under the name where there is little room. */
    sub: (row: T) => string;
    /** With that under the name always. */
    says?: boolean;
    /** Whether it belongs to the one above it, as long as they are sorted by name. */
    below?: (row: T) => boolean;
    filter?: { label: string; of: (row: T) => string };
    selected: string | null;
    /** `open`: with what there is to say about it. */
    select: (id: string, open: boolean) => void;
    /** What stands there if there is nothing. */
    empty: string;
  } = $props();

  const now = $derived(kept[name] ?? { search: "", only: "", by: "", down: false });
  const keep = (change: Partial<Kept>) => (kept[name] = { ...now, ...change });

  const order = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  const choices = $derived(filter ? [...new Set(rows.map(filter.of))].sort(order.compare) : []);
  // A choice nothing has any more would hide all without saying why.
  const only = $derived(choices.includes(now.only) ? now.only : "");
  const shown = $derived.by(() => {
    const words = now.search.toLowerCase().split(/\s+/).filter(Boolean);
    const by = columns.find((column) => column.key === now.by) ?? columns[0]!;
    return rows
      .filter((row) => !only || filter!.of(row) === only)
      .filter((row) => {
        const text = columns.map((column) => column.value(row)).join(" ").toLowerCase();
        return words.every((word) => text.includes(word));
      })
      .sort((a, b) => {
        const [x, y] = [(by.by ?? by.value)(a), (by.by ?? by.value)(b)];
        const first = typeof x === "number" && typeof y === "number" ? x - y : order.compare(`${x}`, `${y}`);
        return (now.down ? -first : first) || order.compare(`${columns[0]!.value(a)}`, `${columns[0]!.value(b)}`);
      });
  });
  const sorted = $derived(now.by || columns[0]!.key);

  const sort = (key: string) => keep({ by: key, down: key === sorted && !now.down });
</script>

<div class="tools">
  <input
    type="search"
    value={now.search}
    oninput={(event) => keep({ search: event.currentTarget.value })}
    onkeydown={(event) => event.key === "Escape" && now.search && (event.stopPropagation(), keep({ search: "" }))}
    placeholder="Search"
    aria-label="Search {label}"
  />
  {#if filter && choices.length > 1}
    <select value={only} onchange={(event) => keep({ only: event.currentTarget.value })} aria-label={filter.label}>
      <option value="">{filter.label}: all</option>
      {#each choices as choice (choice)}<option value={choice}>{choice}</option>{/each}
    </select>
  {/if}
  <small role="status">{shown.length === rows.length ? "" : `${shown.length} of ${rows.length}`}</small>
</div>

{#if !rows.length}
  <p class="none">{empty}</p>
{:else if !shown.length}
  <p class="none">
    Nothing fits. <button class="link" onclick={() => keep({ search: "", only: "" })}>Show all</button>
  </p>
{:else}
  <div class="frame">
    <table aria-label={label}>
      <thead>
        <tr>
          {#each columns as column, at (column.key)}
            <th
              scope="col"
              class:wide={at && !column.stays}
              aria-sort={sorted === column.key ? (now.down ? "descending" : "ascending") : undefined}
            >
              <button onclick={() => sort(column.key)}>
                {column.label}<span aria-hidden="true">{sorted === column.key ? (now.down ? "↓" : "↑") : ""}</span>
              </button>
            </th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each shown as row (row.id)}
          <!-- The button in it does the same for the keyboard. -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <tr class:selected={selected === row.id} onclick={(event) => select(row.id, event.target instanceof Element && !!event.target.closest("button"))}>
            {#each columns as column, at (column.key)}
              {#if at}
                <td class:wide={!column.stays}>
                  {#if column.cell}{@render column.cell(row)}{:else}{column.value(row)}{/if}
                </td>
              {:else}
                <th scope="row" class:below={sorted === columns[0]!.key && below?.(row)}>
                  <button aria-current={selected === row.id ? "true" : undefined}>{column.value(row)}</button>
                  <small class="sub" class:says>{sub(row)}</small>
                </th>
              {/if}
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<style>
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }
  input {
    flex: 0 1 16rem;
    min-width: 8rem;
  }
  .tools small {
    flex: 1;
  }
  .none {
    padding: 2.5rem 1rem;
    border: 1px dashed var(--border);
    border-radius: 4px;
    color: var(--muted-text);
    text-align: center;
  }
  .none button {
    color: var(--fg);
  }
  .frame {
    border: 1px solid var(--border);
    border-radius: 4px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  :is(th, td) {
    padding: 0.4rem 0.75rem;
    border-bottom: 1px solid var(--border);
    font-weight: 400;
    overflow-wrap: anywhere;
    text-align: start;
    vertical-align: top;
  }
  /* One word, not broken in two. */
  td :global(.state) {
    white-space: nowrap;
  }
  thead th {
    padding: 0.2rem 0.45rem;
    white-space: nowrap;
  }
  tbody tr:last-child > * {
    border-bottom: 0;
  }
  thead button {
    display: flex;
    gap: 0.3rem;
    min-height: 0;
    padding: 0.25rem 0.3rem;
    border: 0;
    color: var(--muted-text);
    font-size: 0.85rem;
    font-weight: 500;
  }
  thead button:hover {
    color: var(--fg);
  }
  thead span {
    width: 0.8em;
  }
  tbody button {
    min-height: 0;
    padding: 0;
    border: 0;
    font-weight: 600;
    text-align: start;
  }
  tbody tr {
    cursor: pointer;
  }
  tbody tr:hover {
    background: var(--surface);
  }
  tbody tr:hover button {
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  /* The line says it as well as the ground. */
  tbody .selected,
  tbody .selected:hover {
    background: var(--tint);
  }
  .selected > th {
    box-shadow: inset 3px 0 var(--accent);
  }
  .below {
    padding-left: 2rem;
  }
  .sub {
    display: none;
  }
  .sub.says {
    display: block;
    margin-top: 0.15rem;
  }
  @container (max-width: 40rem) {
    .wide {
      display: none;
    }
    .sub {
      display: block;
      margin-top: 0.15rem;
    }
  }
</style>
