<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The names at providers elsewhere a host tells its address for. One is open at a time, in place of the list. -->
<script lang="ts">
  import AnnouncementForm from "./AnnouncementForm.svelte";
  import type { Cloud } from "./api";
  import { leave } from "./drafts.svelte";
  import { taken } from "./zones";

  let { cloud, host, done, reveal }: { cloud: Cloud; host: string; done: () => Promise<void>; reveal: () => void } = $props();

  const editable = $derived(cloud.me.role === "admin");
  const all = $derived(cloud.announcements.filter((one) => one.host === host));
  /** The one that is open; "": a new one. */
  let open = $state<string | null>(null);

  async function back() {
    if (await leave()) open = null;
  }
</script>

{#if open !== null}
  {#key open}
    <AnnouncementForm {cloud} {host} id={open} {done} {reveal} {back} close={() => (open = null)} />
  {/key}
{:else}
  <p>A name you have at a provider elsewhere can lead to this host as well. The host tells the provider each new address itself.</p>
  {#if all.length}
    <ul>
      {#each all as one (one.id)}
        {@const { state, says } = taken(one)}
        <li>
          <button disabled={!editable} onclick={() => (open = one.id)}>
            <strong>{one.name}</strong>
            <span><i class="dot {state}"></i> {says}</span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  {#if editable}<button class="add" onclick={() => (open = "")}>+ Name at a provider</button>{/if}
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
  .add {
    align-self: start;
  }
</style>
