<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one zone: how it is for others, its records, its name servers, and who may fetch it; or a new one. -->
<script lang="ts">
  import type { Cloud, Selection } from "./api";
  import CopyForm from "./CopyForm.svelte";
  import CopyState from "./CopyState.svelte";
  import Records from "./Records.svelte";
  import Tabs from "./Tabs.svelte";
  import Transfers from "./Transfers.svelte";
  import ZoneServers from "./ZoneServers.svelte";
  import ZoneState from "./ZoneState.svelte";
  import { gates, recordsIn, transfersOf } from "./zones";

  let {
    cloud,
    name,
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    /** None: a new one. */
    name: string | null;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  const uid = $props.id();
  let tab = $state("state");
  const zone = $derived(cloud.zones.find((zone) => zone.name === name));
  const copy = $derived(cloud.copies.find(({ zone }) => zone === name));
  // Where a new one is managed, and its name, whichever it is.
  let here = $state(true);
  let typed = $state("");
</script>

<header>
  <h2 class:name>{name ?? "New zone"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if !name}
  <div class="new">
    {#if gates(cloud).length}
      <div class="where">
        <div class="choice" role="group" aria-label="Where it is managed">
          <button aria-pressed={here} onclick={() => (here = true)}>Managed here</button>
          <button aria-pressed={!here} onclick={() => (here = false)}>Managed elsewhere</button>
        </div>
        <small>
          {here
            ? "Your hosts answer for it, and its records are entered here."
            : "Your hosts fetch it from other name servers and answer for it as well, as it is."}
        </small>
      </div>
    {/if}
    {#if here}
      <ZoneServers {cloud} {done} {close} reveal={() => {}} bind:typed />
    {:else}
      <CopyForm {cloud} {done} {close} reveal={() => {}} bind:typed />
    {/if}
  </div>
{:else if copy}
  <div class="sides">
    <Tabs id={uid} label="About {name}" tabs={[["state", "State"], ["servers", "Servers"]]} bind:value={tab} />
  </div>
  <div id="{uid}-state" role="tabpanel" aria-labelledby="{uid}-state-tab" hidden={tab !== "state"}>
    <CopyState {cloud} {copy} {select} />
  </div>
  <div id="{uid}-servers" role="tabpanel" aria-labelledby="{uid}-servers-tab" hidden={tab !== "servers"}>
    <CopyForm {cloud} {copy} {done} {close} reveal={() => (tab = "servers")} />
  </div>
{:else if zone}
  <div class="sides">
    <Tabs
      id={uid}
      label="About {name}"
      tabs={[
        ["state", "State"],
        ["records", "Records", recordsIn(cloud, name).length],
        ["servers", "Servers"],
        ["transfers", "Transfers", transfersOf(cloud, name).length],
      ]}
      bind:value={tab}
    />
  </div>
  <!-- Hidden, not gone: what is typed in them stays. -->
  <div id="{uid}-state" role="tabpanel" aria-labelledby="{uid}-state-tab" hidden={tab !== "state"}>
    <ZoneState {cloud} {zone} {done} {select} />
  </div>
  <div id="{uid}-records" role="tabpanel" aria-labelledby="{uid}-records-tab" hidden={tab !== "records"}>
    <Records {cloud} zone={name} {done} {select} reveal={() => (tab = "records")} />
  </div>
  <div id="{uid}-servers" role="tabpanel" aria-labelledby="{uid}-servers-tab" hidden={tab !== "servers"}>
    <ZoneServers {cloud} {zone} {done} {close} reveal={() => (tab = "servers")} />
  </div>
  <div id="{uid}-transfers" role="tabpanel" aria-labelledby="{uid}-transfers-tab" hidden={tab !== "transfers"}>
    <Transfers {cloud} {zone} {done} reveal={() => (tab = "transfers")} />
  </div>
{/if}

<style>
  .where {
    display: grid;
    gap: 0.5rem;
    justify-items: start;
  }
  .sides {
    margin: 0.8rem -1rem 0;
    padding: 0 1rem;
    border-bottom: 1px solid var(--border);
  }
  /* Its name, as it was given. */
  h2.name::first-letter {
    text-transform: none;
  }
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* As high as there is room, so that the buttons of a form stand at the bottom. */
  .new,
  [role="tabpanel"]:not([hidden]) {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1rem;
    padding-top: 1rem;
  }
</style>
