<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one rule, as it is or a new one. Made anew for every selection. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type Selection, type Side } from "./api";
  import { draftOf, needless, serviceOf, title, waiting } from "./rules";
  import { Form, toWrong } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import ServicePick from "./ServicePick.svelte";
  import { match } from "./zones";

  let {
    cloud,
    selection,
    done,
    close,
  }: {
    cloud: Cloud;
    selection: NonNullable<Selection>;
    done: (created?: string) => Promise<void>;
    close: () => void;
  } = $props();

  const id = untrack(() => selection.id);
  const rule = $derived(cloud.rules.find((rule) => rule.id === id));
  const admin = $derived(cloud.me.role === "admin");
  // What a device gets to is for administrators to say.
  const editable = $derived(admin || (cloud.me.role === "operator" && rule?.from.kind !== "device"));
  const text = (side?: Side) => (side ? `${side.kind} ${side.id}` : "");
  const side = (text: string) => {
    const [kind, id] = text.split(" ") as [Side["kind"], string];
    return { kind, id };
  };

  const formId = $props.id();
  let element = $state<HTMLFormElement>();
  let tried = $state(false);
  const form = new Form(
    () => (rule ? `the rule ${title(cloud, rule)}` : "the new rule"),
    () => rule && { from: text(rule.from), to: text(rule.to), services: rule.services.map(draftOf), note: rule.note ?? "" },
    () => ({ from: text(selection.from), to: text(selection.to), services: [{ what: "SSH", ports: "" }], note: "" }),
    save,
    () => cloud.revisions[id ?? ""],
  );
  const draft = $derived(form.draft);

  const sides = $derived(draft.from && draft.to ? { from: side(draft.from), to: side(draft.to) } : undefined);
  const open = $derived(sides && needless(cloud, sides.from, sides.to));
  const portless = $derived(draft.services.some((service) => !serviceOf(service)));
  const late = $derived(waiting(cloud));
  // Between networks, a network means the machines that have it as their first.
  const across = $derived(sides && draft.from !== draft.to && [sides.from, sides.to].some((side) => side.kind === "network"));

  async function save(): Promise<boolean> {
    tried = true;
    const services = draft.services.map(serviceOf).filter((service) => !!service);
    const params = { path: { id: id ?? "" }, header: match(form.revision) };
    const body = sides && !portless && { ...sides, services, note: draft.note.trim() };
    const answer =
      body && (await form.attempt(() => (id ? api.PUT("/api/v1/rules/{id}", { params, body }) : api.POST("/api/v1/rules", { body }))));
    if (!answer) {
      await toWrong(element);
      return false;
    }
    form.settle();
    tried = false;
    await done(id ? undefined : answer.data?.id);
    return true;
  }

  async function remove() {
    if (!id || !rule || !confirm(`Remove the rule ${title(cloud, rule)}? What goes on because of it ends.`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/rules/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }
</script>

{#snippet choices(devices: boolean)}
  <option value="" disabled>choose …</option>
  <optgroup label="Machines">
    {#each cloud.vms as vm (vm.id)}<option value="vm {vm.id}">{vm.name}{vm.interfaces.length ? "" : " (in no network)"}</option>{/each}
  </optgroup>
  <optgroup label="All of a network">
    {#each cloud.networks as network (network.id)}<option value="network {network.id}">{network.name}</option>{/each}
  </optgroup>
  {#if devices}
    <optgroup label="Devices">
      {#each cloud.devices as device (device.id)}<option value="device {device.id}">{device.name}</option>{/each}
    </optgroup>
  {/if}
{/snippet}

<header>
  <h2 class:name={id}>{rule ? title(cloud, rule) : "New rule"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

<form id={formId} bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
  <fieldset class:reading={!editable} disabled={!editable || form.busy}>
    <Field label="Who begins" error={tried && !draft.from ? "Choose a machine or a network." : form.at("from")}>
      {#snippet children(at)}<select {...at} bind:value={draft.from}>{@render choices(!!cloud.devices.length && (admin || rule?.from.kind === "device"))}</select>{/snippet}
    </Field>
    <Field label="Who is reached" error={tried && !draft.to ? "Choose a machine or a network." : form.at("to")} hint="Its own firewall has to let it in as well. Answers come back by themselves.">
      {#snippet children(at)}<select {...at} bind:value={draft.to}>{@render choices(false)}</select>{/snippet}
    </Field>
    <div class="group" role="group" aria-labelledby="{formId}-with">
      <strong id="{formId}-with">With what</strong>
      {#each draft.services as _, at (at)}
        <div class="service">
          <ServicePick bind:draft={draft.services[at]!} {tried} />
          {#if draft.services.length > 1}
            <button type="button" class="plain" onclick={() => draft.services.splice(at, 1)} aria-label="Remove this service">×</button>
          {/if}
        </div>
      {/each}
      {#if tried && portless}<small class="error">A port from 1 to 65535, or two such as 8000-8100.</small>{/if}
      {#if draft.services.length < 32}
        <button type="button" onclick={() => draft.services.push({ what: "tcp", ports: "" })}>Add a service</button>
      {/if}
    </div>
    <Field label="What for" error={form.at("note")} hint="For whoever reads it later.">
      {#snippet children(at)}<input {...at} bind:value={draft.note} maxlength="200" placeholder="the shop reads its orders" />{/snippet}
    </Field>
    {#if open}
      <p class="hint">Not needed: {open.name} is open, all in it reach each other. The rule counts once it is closed.</p>
    {:else if across}
      <small>Towards another network, a network means the machines that have it as their first.</small>
    {/if}
  </fieldset>
</form>
{#if sides?.from.kind === "device" && (!id || form.changed)}
  <p class="late">If it did not reach this before, the device needs another line in its configuration. What it needs then stands at the device.</p>
{/if}
{#if id && late.length}<p class="late">Not confirmed yet by {late.join(", ")}.</p>{/if}
{#if editable}
  <Foot
    form={formId}
    fresh={!id}
    add="Allow"
    changed={form.changed}
    busy={form.busy}
    problem={form.besides("from", "to", "note")}
    undo={() => (form.undo(), (tried = false))}
    {remove}
    cancel={() => (form.undo(), close())}
  />
{/if}

<style>
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* The names, as they were given. */
  h2.name::first-letter {
    text-transform: none;
  }
  form {
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
  }
  strong {
    font-weight: 500;
  }
  .service {
    display: flex;
    gap: 0.35rem;
  }
  .group {
    display: grid;
    gap: 0.35rem;
  }
  .group > button {
    justify-self: start;
  }
  .hint,
  .late {
    color: var(--muted-text);
    font-size: 0.875rem;
  }
  .late {
    margin-top: 1rem;
  }
</style>
