<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one web address: where it leads, whether others find it, and its certificate. It is changed at its machine. -->
<script lang="ts">
  import type { Cloud, Selection } from "./api";
  import Check from "./Check.svelte";
  import WebState from "./WebState.svelte";
  import { hostName, zoneOf } from "./zones";

  let {
    cloud,
    name,
    done,
    select,
    close,
  }: { cloud: Cloud; name: string; done: () => Promise<void>; select: (selection: Selection) => void; close: () => void } = $props();

  const way = $derived(cloud.ways.find((way) => way.name === name));
  const vm = $derived(cloud.vms.find(({ id }) => id === way?.vm));
  const port = $derived(vm?.ways.find((way) => way.name === name)?.port);
  const zone = $derived(zoneOf(cloud, name));
</script>

<header>
  <h2>{name}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if way}
  <div class="parts">
    <dl>
      <dt>Leads to</dt>
      <dd><button class="link" onclick={() => select({ kind: "vm", id: way.vm })}>{vm?.name ?? "?"}</button>{port ? `, port ${port}` : ""}</dd>
      <dt>Through</dt>
      <dd><button class="link" onclick={() => select({ kind: "host", id: way.host })}>{hostName(cloud, way.host)}</button></dd>
      {#if zone}
        <dt>Zone</dt>
        <dd><button class="link" onclick={() => select({ kind: "zone", id: zone.name })}>{zone.name}</button></dd>
      {/if}
    </dl>

    <WebState {cloud} {way} {select} />

    <Check kind="ways" {name} checked={way.dns.checked_ms} {done} />
    <p><small>It is changed or taken out at the machine, under <em>Web addresses</em>.</small></p>
  </div>
{/if}

<style>
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  h2::first-letter {
    text-transform: none;
  }
  .parts {
    display: grid;
    gap: 1.1rem;
    margin-top: 1rem;
  }
  dd button {
    display: inline;
  }
</style>
