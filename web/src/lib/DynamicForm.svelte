<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A new device elsewhere that reports the address of a name. The first one also says where all of them report. -->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type Cloud } from "./api";
  import { Form } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { handPassword } from "./handed.svelte";
  import { gates, tidy } from "./zones";

  let { cloud, done, close }: { cloud: Cloud; done: (created?: string) => Promise<void>; close: () => void } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  let tried = $state(false);
  // Which of the two the server spoke against.
  let about = $state<"name" | "place">("name");
  const able = $derived(gates(cloud));
  const zone = $derived(cloud.zones[0]?.name);
  const form = new Form(
    () => "the new DynDNS name",
    () => undefined,
    () => ({ name: "", place: untrack(() => (zone ? `dyn.${zone}` : "")), host: untrack(() => able[0]?.id ?? "") }),
    save,
  );
  const draft = $derived(form.draft);
  const unnamed = $derived(tried && !draft.name.trim() ? "It needs a name." : undefined);
  const said = (of: typeof about, field: string) => (about === of ? form.at(field) : undefined);

  async function save(): Promise<boolean> {
    tried = true;
    const name = tidy(draft.name);
    let made;
    if (name) {
      about = "place";
      const body = { name: tidy(draft.place), host: draft.host };
      if (cloud.updates || (await form.attempt(() => api.PUT("/api/v1/updates", { body })))) {
        about = "name";
        made = await form.attempt(() => api.POST("/api/v1/dynamics", { body: { name } }));
        // The place is there now, whatever became of the name.
        if (!made && !cloud.updates) await done();
      }
    }
    if (!made) {
      await tick();
      element?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return false;
    }
    form.settle();
    if (made.data) handPassword(made.data);
    await done(made.data?.dynamic.id);
    return true;
  }

  const first = (node: HTMLElement) => untrack(() => node.querySelector<HTMLElement>("input")?.focus());
</script>

<header>
  <h2>New DynDNS name</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if !zone || !able.length}
  <p class="none">A device reports the address of a name in one of your zones. Add a zone under <a href="#domains">Domains</a> first.</p>
{:else}
  <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
    <p>A router or a server whose address changes, such as at home. It says by itself where it is, and the name leads there (DynDNS).</p>
    <fieldset disabled={form.busy}>
      <div {@attach first}>
        <Field label="Name" error={unnamed ?? said("name", "name")} hint="A whole one in a zone that is managed here, which has no address yet.">
          {#snippet children(at)}
            <input {...at} bind:value={draft.name} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="home.{zone}" />
          {/snippet}
        </Field>
      </div>
      {#if !cloud.updates}
        <Field label="Where devices report" error={said("place", "name")} hint="A name of its own, once for all devices. It gets a certificate by itself.">
          {#snippet children(at)}
            <input {...at} bind:value={draft.place} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="dyn.{zone}" />
          {/snippet}
        </Field>
        {#if able.length > 1}
          <Field label="At the host" error={said("place", "host")}>
            {#snippet children(at)}
              <select {...at} bind:value={draft.host}>
                {#each able as host (host.id)}<option value={host.id}>{host.name}</option>{/each}
              </select>
            {/snippet}
          </Field>
        {/if}
      {/if}
    </fieldset>
  </form>
  <Foot
    form="{uid}-form"
    fresh
    changed={form.changed}
    busy={form.busy}
    problem={unnamed || said(about, "name") || (about === "place" && able.length > 1 && said("place", "host")) ? "" : form.problem}
    undo={() => form.undo()}
    remove={() => {}}
    cancel={() => (form.undo(), close())}
  />
{/if}

<style>
  form {
    display: grid;
    gap: 1.1rem;
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
    margin: 0;
  }
  form > p,
  .none {
    margin: 0.8rem 0 0;
  }
</style>
