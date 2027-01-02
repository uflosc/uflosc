<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of a name whose address a device elsewhere reports: where it leads, and what is entered at the device. -->
<script lang="ts">
  import { ago, api, when, type Cloud, type Selection } from "./api";
  import Copy from "./Copy.svelte";
  import { Form } from "./drafts.svelte";
  import Fact from "./Fact.svelte";
  import { atDevice, handPassword } from "./handed.svelte";
  import { sentence } from "./messages";
  import More from "./More.svelte";
  import { match, reported, zoneOf } from "./zones";

  let {
    cloud,
    id,
    done,
    select,
    close,
  }: { cloud: Cloud; id: string; done: () => Promise<void>; select: (selection: Selection) => void; close: () => void } = $props();

  const admin = $derived(cloud.me.role === "admin");
  const device = $derived(cloud.dynamics.find((one) => one.id === id));
  const zone = $derived(device && zoneOf(cloud, device.name));
  const addresses = $derived([device?.ipv4, device?.ipv6].filter((at) => !!at) as string[]);
  // Nothing is typed here: only for what the server says.
  const form = new Form(() => device?.name ?? "", () => undefined, () => ({}), async () => true);

  const heard = (time_ms: number) => (Date.now() - time_ms < 86_400_000 ? ago(Math.max(0, Math.round((Date.now() - time_ms) / 1000))) : when(time_ms));

  async function renew() {
    if (!confirm(`Make another password for ${device!.name}? The one it has is worth nothing at once.`)) return;
    const answer = await form.attempt(() => api.POST("/api/v1/dynamics/{id}/password", { params: { path: { id } } }));
    if (answer?.data) handPassword(answer.data);
    await done();
  }

  async function remove() {
    if (!confirm(`Remove ${device!.name}? The device cannot report any more, and the name has no address from then on.`)) return;
    const params = { path: { id }, header: match(cloud.revisions[id]) };
    if (!(await form.attempt(() => api.DELETE("/api/v1/dynamics/{id}", { params })))) return;
    close();
    await done();
  }
</script>

<header>
  <h2>{device?.name ?? ""}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#snippet enter()}
  {#if cloud.updates}
    {#each atDevice(cloud.updates.url, device!) as { label, also, text } (label)}
      <div class="entry"><span>{label} {#if also}<small>{also}</small>{/if}</span><Copy {text} what={label} /></div>
    {/each}
    <small>The password was shown when it was made. If nobody has it, make another one.</small>
  {/if}
{/snippet}

{#if device}
  <div class="parts">
    <Fact state={reported(device).state} title={addresses.length ? `Leads to ${addresses.join(" and ")}` : "Nothing reported yet"}>
      {#if device.problem}<p class="error">{sentence(device.problem)}</p>{/if}
      {#if addresses.length && device.changed_ms}<small>Since {when(device.changed_ms)}.</small>{/if}
      <small>{device.seen_ms ? `Reported last ${heard(device.seen_ms)}.` : addresses.length ? "No report since the management layer started." : "The name has no address until then."}</small>
    </Fact>

    {#if !cloud.updates}
      <Fact state="problem" title="There is no place to report at">
        <p>Somebody took it out: this device cannot report.</p>
        {#if admin}<button onclick={() => select({ kind: "reports", id: null })}>Say where devices report</button>{/if}
      </Fact>
    {:else if addresses.length}
      <More title="What is entered at the device" says="dyndns2">{@render enter()}</More>
    {:else}
      <Fact state="" title="What is entered at the device">{@render enter()}</Fact>
    {/if}

    <dl>
      {#if cloud.updates}
        <dt>Reports at</dt>
        <dd><button class="link" onclick={() => select({ kind: "reports", id: cloud.updates!.name })}>{cloud.updates.name}</button></dd>
      {/if}
      {#if zone}
        <dt>Zone</dt>
        <dd><button class="link" onclick={() => select({ kind: "zone", id: zone.name })}>{zone.name}</button></dd>
      {/if}
    </dl>

    {#if admin}
      {#if form.problem}<p class="error" role="alert">{form.problem}</p>{/if}
      <div class="actions">
        <button onclick={renew} disabled={form.busy}>Another password</button>
        <button class="danger" onclick={remove} disabled={form.busy}>Remove</button>
      </div>
    {/if}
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
  .entry {
    display: grid;
    gap: 0.25rem;
  }
  dd button {
    display: inline;
  }
</style>
