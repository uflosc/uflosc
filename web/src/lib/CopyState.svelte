<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How the hosts are doing with a zone that is managed elsewhere, and what is to be entered there. -->
<script lang="ts">
  import { ago, when, type Cloud, type Fetched, type Selection } from "./api";
  import Copy from "./Copy.svelte";
  import Fact from "./Fact.svelte";
  import { sentence } from "./messages";
  import More from "./More.svelte";
  import { answering, arrived, hostName } from "./zones";

  let { cloud, copy, select }: { cloud: Cloud; copy: Fetched; select: (selection: Selection) => void } = $props();

  // Once they had it, the other side is set up; what is wrong later stands at the host.
  const had = $derived(copy.hosts.every(({ serial }) => serial != null));
  const all = $derived(had && !copy.hosts.some(({ expired }) => expired));
  const addresses = $derived(answering(copy).addresses);
  const heard = (time_ms: number) => (Date.now() - time_ms < 86_400_000 ? ago(Math.max(0, Math.round((Date.now() - time_ms) / 1000))) : when(time_ms));
</script>

{#snippet enter()}
  <p>
    Let these addresses fetch it{copy.keys.length ? `, with the key ${copy.keys.map(({ name }) => name).join(" or ")}` : ""}, and have them told of
    changes (NOTIFY):
  </p>
  <div class="entries">{#each addresses as text (text)}<Copy {text} what={text} />{/each}</div>
  <p>{all ? "Every host has it: now they can be its name servers there." : "Once every host has it, and not before, enter your hosts as its name servers there."}</p>
{/snippet}

{#each copy.hosts as host (host.host)}
  {@const { state, says } = arrived(cloud, host)}
  <Fact {state} title="{hostName(cloud, host.host)}: {says}">
    {#if host.problem}<p>{sentence(host.problem)}</p>{/if}
    {#if host.expired}
      <p>It answers with an error until the other side is back: nobody told it for too long that what it has is still right.</p>
    {:else if host.problem && host.serial != null}
      <p>It goes on with what it has.</p>
    {/if}
    {#if host.serial != null}
      <small>Serial number {host.serial}{host.checked_ms ? `, confirmed ${heard(host.checked_ms)}` : ""}</small>
    {/if}
  </Fact>
{/each}

{#if had}
  <More title="What is entered where it is managed" says="{addresses.length} {addresses.length === 1 ? 'address' : 'addresses'}">{@render enter()}</More>
{:else}
  <Fact state="" title="Where it is managed">{@render enter()}</Fact>
{/if}

<dl>
  <dt>Fetched from</dt>
  <dd>{copy.from.join(", ")}</dd>
  <dt>{copy.keys.length === 2 ? "Keys" : "Key"}</dt>
  <dd class:bad={!copy.keys.length}>{copy.keys.map(({ name }) => name).join(", ") || "none: only the address counts"}</dd>
  {#if copy.hosts.length === 1}
    <dt>Host</dt>
    <dd><button class="link" onclick={() => select({ kind: "host", id: copy.hosts[0]!.host })}>{hostName(cloud, copy.hosts[0]!.host)}</button></dd>
  {/if}
</dl>
<small>Records and web addresses in it are entered where it is managed. Here nothing in it is changed or signed.</small>

<style>
  .entries {
    display: grid;
    gap: 0.35rem;
  }
  dd {
    overflow-wrap: anywhere;
  }
  .bad {
    color: var(--bad);
  }
</style>
