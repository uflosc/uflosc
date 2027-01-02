<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How a zone is for others: what is entered where the domain above is managed, and what is to be entered there. -->
<script lang="ts">
  import type { Cloud, Selection, Zone } from "./api";
  import Check from "./Check.svelte";
  import Copy from "./Copy.svelte";
  import Fact from "./Fact.svelte";
  import { sentence } from "./messages";
  import More from "./More.svelte";
  import { delegated, entry, hostName, secured, unsigned } from "./zones";

  let {
    cloud,
    zone,
    done,
    select,
  }: { cloud: Cloud; zone: Zone; done: () => Promise<void>; select: (selection: Selection) => void } = $props();

  const delegation = $derived(zone.delegation);
  const there = $derived(delegated(zone));
  const sec = $derived(secured(cloud, zone));
  const waits = $derived(unsigned(cloud, zone));
  const wrong = $derived(zone.foreign.filter(({ problem }) => problem));
  const hosts = $derived([...new Set(zone.servers.map(({ host }) => host))]);
  const right = $derived(there.state === "online");

  const entries = $derived([
    ...zone.servers.map(({ name }) => `${zone.name} NS ${name}`),
    ...zone.foreign.map(({ name }) => `${zone.name} NS ${name}`),
    ...zone.servers.flatMap(({ name, address, ipv6 }) => [address, ipv6].flatMap((at) => (at ? entry(name, at) : []))),
  ]);

  const TITLES = {
    online: "Handed over to your name servers",
    working: "Not handed over yet",
    planned: "Not known whether it is handed over",
    problem: "Not entered as it should be",
  };
  const PROTECTED = {
    online: "DNSSEC: protected",
    working: "DNSSEC: the entry is missing",
    planned: "DNSSEC: not yet",
    problem: "DNSSEC: the entry is wrong",
  };
</script>

{#snippet enter()}
  <div class="entries">
    {#each entries as text (text)}<Copy {text} what={text} />{/each}
  </div>
  <small>
    Enter all of them where the domain above {zone.name} is managed, and no other name servers.
    {#if zone.foreign.length}Those elsewhere get no address: that is the business of their own domain.{/if}
  </small>
{/snippet}

<Fact state={there.state} title={TITLES[there.state]}>
  {#if delegation.problem && delegation.ds !== "wrong"}<p>{sentence(delegation.problem)}</p>{/if}
  {#if !right && delegation.found.length}<p>Entered there now: {delegation.found.join(", ")}.</p>{/if}
  {#if !right}{@render enter()}{/if}
</Fact>

<Fact state={sec.state} title={wrong.length ? "DNSSEC: not at all name servers" : PROTECTED[sec.state]}>
  {#if wrong.length}
    {#each wrong as { name, problem } (name)}<p><strong>{name}</strong>: {problem}.</p>{/each}
    {#if delegation.ds === "right" || delegation.ds === "wrong"}
      <p class="error">Take the entry <code>DS</code> out above until they do. Whoever checks signatures does not find {zone.name} at those.</p>
    {/if}
    <small>The entry for DNSSEC comes here once every name server elsewhere answers with the signatures of this cloud.</small>
  {:else if waits.length}
    {#if delegation.ds === "wrong"}
      <p>The entry <code>DS</code> above is for another key: whoever checks signatures finds nothing in the zone. Take it out there.</p>
    {/if}
    <p>Its entry comes here once {waits.join(" and ")} {waits.length === 1 ? "answers" : "answer"} with signatures.</p>
  {:else if zone.ds}
    {#if delegation.ds !== "right"}
      {#if delegation.ds === "wrong"}<p>The entry above is for another key: whoever checks signatures finds nothing in the zone. Put this one in its place:</p>{/if}
      <Copy text="{zone.name} DS {zone.ds}" what="the entry DS" />
      <small>Enter it above as well: then nobody can answer in the place of your name servers.</small>
      {#if zone.dnskey}
        <More title="Asked for the key instead?" says="DNSKEY"><Copy text="{zone.name} DNSKEY {zone.dnskey}" what="the entry DNSKEY" /></More>
      {/if}
    {/if}
  {/if}
</Fact>

{#if hosts.length === 1 && !zone.foreign.length}
  <Fact state="" title="One host answers">
    <p>
      While <button class="link" onclick={() => select({ kind: "host", id: hosts[0]! })}>{hostName(cloud, hosts[0]!)}</button> is down, nothing in
      {zone.name} is found{zone.servers.length > 1 ? ": all its names lead to it" : ""}. A second one is added under <em>Servers</em>.
    </p>
  </Fact>
{/if}

{#if zone.changing.length}
  <Fact state="working" title="The address of a name server changes">
    <p>
      {#each zone.changing as host, at (host)}{at ? ", " : ""}<button class="link" onclick={() => select({ kind: "host", id: host })}>{hostName(cloud, host)}</button
        >{/each} gets another address every now and then. Above {zone.name} nobody follows that: then the whole domain is away until you enter the new one there.
    </p>
    <small>Better let only hosts answer that stay where they are.</small>
  </Fact>
{/if}

<Check kind="zones" name={zone.name} checked={delegation.checked_ms} {done} />

{#if right}<More title="What is entered above" says="{entries.length} entries">{@render enter()}</More>{/if}
{#if sec.state === "online" && zone.ds}
  <More title="The entry for DNSSEC" says="DS"><Copy text="{zone.name} DS {zone.ds}" what="the entry DS" /></More>
{/if}

<style>
  .entries {
    display: grid;
    gap: 0.35rem;
  }
</style>
