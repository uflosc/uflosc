<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of the place where devices elsewhere report their address: a name of its own at a host. -->
<script lang="ts">
  import { tick } from "svelte";
  import { api, type Cloud, type Selection } from "./api";
  import Check from "./Check.svelte";
  import { Form } from "./drafts.svelte";
  import Fact from "./Fact.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import WebState from "./WebState.svelte";
  import { gates, tidy } from "./zones";

  let {
    cloud,
    done,
    select,
    close,
  }: { cloud: Cloud; done: (created?: string) => Promise<void>; select: (selection: Selection) => void; close: () => void } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  const admin = $derived(cloud.me.role === "admin");
  const place = $derived(cloud.updates);
  const form = new Form(
    () => "where devices report",
    () => (place ? { name: place.name, host: place.host } : undefined),
    () => ({ name: cloud.zones[0] ? `dyn.${cloud.zones[0].name}` : "", host: gates(cloud)[0]?.id ?? "" }),
    save,
  );
  const draft = $derived(form.draft);

  async function save(): Promise<boolean> {
    const body = { name: tidy(draft.name), host: draft.host };
    if (!(await form.attempt(() => api.PUT("/api/v1/updates", { body })))) {
      await tick();
      element?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return false;
    }
    form.settle();
    await done(body.name);
    return true;
  }

  async function remove() {
    if (!confirm("Take no more reports? No device can report its address any more. The names keep those they have.")) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/updates")))) return;
    close();
    await done();
  }
</script>

<header>
  <h2>Where devices report</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

<div class="parts">
  {#if place}
    {#if !place.listens}
      <Fact state="problem" title="The management layer takes no reports">
        <p>It was started without an address for them: it needs <code>--updates</code>, or <code>updates</code> in its configuration.</p>
      </Fact>
    {/if}
    <WebState {cloud} way={place} {select} />
    <Check kind="updates" name={place.name} checked={place.dns.checked_ms} {done} />
  {/if}
  <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
    <fieldset class:reading={!admin} disabled={!admin || form.busy}>
      <Field label="Name" error={form.at("name")} hint="Devices report here and reach nothing else.">
        {#snippet children(at)}
          <input {...at} bind:value={draft.name} maxlength="253" spellcheck="false" autocapitalize="off" />
        {/snippet}
      </Field>
      <Field label="At the host" error={form.at("host")}>
        {#snippet children(at)}
          <select {...at} bind:value={draft.host}>
            {#each gates(cloud) as host (host.id)}<option value={host.id}>{host.name}</option>{/each}
          </select>
        {/snippet}
      </Field>
      {#if cloud.dynamics.length && tidy(draft.name) !== place?.name}
        <p role="status"><strong>It has to be entered at every device.</strong> Until then they cannot report.</p>
      {/if}
    </fieldset>
  </form>
</div>
{#if admin}
  <Foot
    form="{uid}-form"
    fresh={!place}
    changed={form.changed}
    busy={form.busy}
    problem={form.besides("name", "host")}
    undo={() => form.undo()}
    {remove}
    cancel={() => (form.undo(), close())}
  />
{/if}

<style>
  .parts {
    display: grid;
    gap: 1.1rem;
    margin-top: 1rem;
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
    margin: 0;
  }
</style>
