<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What a zone says: the records somebody wrote, and what comes by itself. One is open at a time, in place of the list. -->
<script lang="ts">
  import type { Cloud, Selection } from "./api";
  import { leave } from "./drafts.svelte";
  import RecordForm from "./RecordForm.svelte";
  import { says } from "./records";
  import { recordsIn, reported, short, zoneOf } from "./zones";

  let {
    cloud,
    zone,
    done,
    select,
    reveal,
  }: { cloud: Cloud; zone: string; done: () => Promise<void>; select: (selection: Selection) => void; reveal: () => void } = $props();

  const editable = $derived(cloud.me.role === "admin");
  const records = $derived(
    recordsIn(cloud, zone).sort((a, b) => short(a.name, zone).localeCompare(short(b.name, zone)) || a.data.type.localeCompare(b.data.type)),
  );
  const ways = $derived(
    [
      ...cloud.ways.map(({ name, vm }) => ({ name, to: { kind: "way" as const, id: name }, says: `web address of ${cloud.vms.find(({ id }) => id === vm)?.name ?? "?"}` })),
      ...cloud.redirects.flatMap(({ id, names, target }) => names.map((name) => ({ name, to: { kind: "redirect" as const, id }, says: `redirects to ${target}` }))),
    ].filter(({ name }) => zoneOf(cloud, name)?.name === zone),
  );
  const devices = $derived(cloud.dynamics.filter(({ name }) => zoneOf(cloud, name)?.name === zone));
  const place = $derived(cloud.updates && zoneOf(cloud, cloud.updates.name)?.name === zone ? cloud.updates : undefined);
  /** The record that is open; "": a new one. */
  let open = $state<string | null>(null);

  async function back() {
    if (await leave()) open = null;
  }
</script>

{#if open !== null}
  {#key open}
    <RecordForm {cloud} {zone} id={open} {done} {reveal} {back} close={() => (open = null)} />
  {/key}
{:else}
  {#if records.length || ways.length || devices.length || place}
    <ul>
      {#each records as record (record.id)}
        <li>
          <button disabled={!editable} onclick={() => (open = record.id)}>
            <strong>{short(record.name, zone)}</strong>
            <small>{record.data.type}</small>
            <code title={says(record.data)}>{says(record.data)}</code>
          </button>
        </li>
      {/each}
      {#each ways as way (way.name)}
        <li>
          <button onclick={() => select(way.to)}>
            <strong>{short(way.name, zone)}</strong>
            <small>by itself</small>
            <span title={way.says}>{way.says}</span>
          </button>
        </li>
      {/each}
      {#each devices as device (device.id)}
        <li>
          <button onclick={() => select({ kind: "dynamic", id: device.id })}>
            <strong>{short(device.name, zone)}</strong>
            <small>by a device</small>
            <span>{reported(device).says}</span>
          </button>
        </li>
      {/each}
      {#if place}
        <li>
          <button onclick={() => select({ kind: "reports", id: place.name })}>
            <strong>{short(place.name, zone)}</strong>
            <small>by itself</small>
            <span>where devices report</span>
          </button>
        </li>
      {/if}
    </ul>
  {:else}
    <p>Nothing in it yet. Web addresses and redirects come by themselves.</p>
  {/if}
  {#if editable}<button class="add" onclick={() => (open = "")}>+ Record</button>{/if}
{/if}

<style>
  ul {
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 4px;
    list-style: none;
  }
  li + li {
    border-top: 1px solid var(--border);
  }
  li button {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 0.15rem 0.5rem;
    width: 100%;
    padding: 0.45rem 0.65rem;
    border: 0;
    border-radius: 3px;
    overflow-wrap: anywhere;
    text-align: start;
  }
  li button:hover:not(:disabled) {
    background: var(--hover);
  }
  li button:disabled {
    opacity: 1;
  }
  /* A key has hundreds of characters: one line of it here, all of it where it is changed. */
  :is(code, li span) {
    grid-column: 1 / -1;
    overflow: hidden;
    color: var(--muted-text);
    font-size: 0.8rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .add {
    justify-self: start;
    align-self: start;
  }
</style>
