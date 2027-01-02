<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How a name of the web at a host is for others: where its DNS leads, and its certificate. -->
<script lang="ts">
  import { when, type Cloud, type Selection, type Way } from "./api";
  import Copy from "./Copy.svelte";
  import Fact from "./Fact.svelte";
  import { sentence } from "./messages";
  import { addressesOf, certified, entry, hostName, leads, zoneOf } from "./zones";

  let {
    cloud,
    way,
    select,
  }: { cloud: Cloud; way: Pick<Way, "name" | "host" | "dns" | "certificate" | "problem">; select: (selection: Selection) => void } = $props();

  const { dns, certificate, problem } = $derived(way);
  const zone = $derived(zoneOf(cloud, way.name));
  const entries = $derived(addressesOf(cloud, cloud.hosts.find(({ id }) => id === way.host)).map((address) => entry(way.name, address)));
  const TITLES = {
    here: "Its DNS leads here",
    elsewhere: "Its DNS leads to another computer",
    missing: "There is no entry for it in DNS",
    unknown: "Not known where its DNS leads",
  };
</script>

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
