<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one web address: where it leads, whether others find it, and its certificate. It is changed at its machine. -->
<script lang="ts">
  import { when, type Cloud, type Selection } from "./api";
  import Check from "./Check.svelte";
  import Copy from "./Copy.svelte";
  import Fact from "./Fact.svelte";
  import { sentence } from "./messages";
  import { addressesOf, certified, entry, hostName, leads, zoneOf } from "./zones";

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
  const entries = $derived(addressesOf(cloud.hosts.find(({ id }) => id === way?.host)).map((address) => entry(name, address)));
  const TITLES = {
    here: "Its DNS leads here",
    elsewhere: "Its DNS leads to another computer",
    missing: "There is no entry for it in DNS",
    unknown: "Not known where its DNS leads",
  };
</script>

<header>
  <h2>{name}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if way}
  {@const { dns, certificate, problem } = way}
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

    <Fact state={leads(way).state} title={TITLES[dns.state]}>
      {#if dns.found.length && dns.state !== "here"}<p>Found: {dns.found.join(", ")}.</p>{/if}
      {#if dns.state === "elsewhere" || dns.state === "missing"}
        {#if zone}
          <p>
            Its entry is in the zone <button class="link" onclick={() => select({ kind: "zone", id: zone.name })}>{zone.name}</button> by itself. Others
            find it once that is handed over.
          </p>
        {:else}
          {#each entries as text (text)}<Copy {text} what={text} />{/each}
          <small>Enter {entries.length > 1 ? "these" : "this"} where its domain is managed, in place of other addresses.</small>
        {/if}
      {/if}
    </Fact>

    <Fact
      state={certified(way).state}
      title={certificate ? (certificate.not_after_ms < Date.now() ? "Its certificate ran out" : `Certificate: ${certified(way).says}`) : problem ? "No certificate" : "No certificate yet"}
    >
      {#if certificate}<p>From {certificate.issuer}, good until {when(certificate.not_after_ms)}.</p>{/if}
      {#if problem}
        <p class="error">{sentence(problem.text)}</p>
        <small>
          {problem.time_ms ? `Last tried ${when(problem.time_ms)}.` : ""}
          {#if dns.state !== "here" && dns.state !== "unknown"}The authority can only see that the name is yours once its DNS leads here.{/if}
        </small>
      {:else if !certificate}
        <small>{hostName(cloud, way.host)} gets one by itself once the name leads to it.</small>
      {/if}
    </Fact>

    <Check kind="ways" {name} checked={dns.checked_ms} {done} />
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
