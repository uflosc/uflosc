<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Who elsewhere may fetch a zone. One is open at a time, in place of the list. -->
<script lang="ts">
  import type { Cloud, Secret, Zone } from "./api";
  import { leave } from "./drafts.svelte";
  import TransferForm from "./TransferForm.svelte";
  import { hostName, transfersOf } from "./zones";

  let {
    cloud,
    zone,
    done,
    reveal,
    made,
  }: {
    cloud: Cloud;
    zone: Zone;
    done: () => Promise<void>;
    reveal: () => void;
    /** Shows secrets that were made now. */
    made: (secrets: Secret[]) => void;
  } = $props();

  const editable = $derived(cloud.me.role === "admin");
  const all = $derived(transfersOf(cloud, zone.name));
  // Hosts nobody fetches from yet: their agents are from before.
  const old = $derived([...new Set(zone.servers.filter(({ keys }) => !keys).map(({ host }) => hostName(cloud, host)))]);
  /** The one that is open; "": a new one. */
  let open = $state<string | null>(null);

  async function back() {
    if (await leave()) open = null;
  }
</script>

{#if open !== null}
  {#key open}
    <TransferForm {cloud} zone={zone.name} id={open} {done} {reveal} {made} {back} close={() => (open = null)} />
  {/key}
{:else}
  <p>
    {#if all.length}
      These name servers elsewhere may fetch all of {zone.name}. Nobody else may.
    {:else}
      Nobody may fetch all of {zone.name}. A name server elsewhere, such as one of your registrar, needs that to answer for it as well.
    {/if}
  </p>
  {#if all.length}
    <ul>
      {#each all as transfer (transfer.id)}
        <li>
          <button disabled={!editable} onclick={() => (open = transfer.id)}>
            <strong>{transfer.name}</strong>
            <span class:bad={!transfer.keys.length}>
              {transfer.keys.length ? (transfer.keys.length === 1 ? "with a key" : "with two keys") : "without a key: only the address counts"}
            </span>
            <span>from {transfer.addresses.join(", ") || "everywhere"}</span>
          </button>
        </li>
      {/each}
    </ul>
    {#if old.length}
      <p class="error">Nobody can fetch from {old.join(" and ")} yet: {old.length > 1 ? "their agents have" : "its agent has"} not joined, or {old.length > 1 ? "need" : "needs"} an update.</p>
    {/if}
  {/if}
  {#if editable}<button class="add" onclick={() => (open = "")}>+ Name server elsewhere</button>{/if}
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
    gap: 0.15rem;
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
  span {
    color: var(--muted-text);
    font-size: 0.8rem;
  }
  .bad {
    color: var(--bad);
  }
  .add {
    align-self: start;
  }
</style>
