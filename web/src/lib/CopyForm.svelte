<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A zone that is managed elsewhere: which hosts fetch it and answer for it, from where, and with which keys. Or a new one. -->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type Cloud, type Fetched } from "./api";
  import { Form } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { freshKey, keptKeys, keyBody, lines } from "./keys";
  import Keys from "./Keys.svelte";
  import { handKeys } from "./handed.svelte";
  import { addressesOf, answering, gates, match, tidy } from "./zones";

  let {
    cloud,
    copy,
    done,
    close,
    reveal,
    typed = $bindable(""),
  }: {
    cloud: Cloud;
    /** None: a new one. */
    copy?: Fetched;
    done: (created?: string) => Promise<void>;
    close: () => void;
    /** Shows this, if something in it is wrong. */
    reveal: () => void;
    /** The name of a new one, as far as it was typed. */
    typed?: string;
  } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  const editable = $derived(cloud.me.role === "admin");
  const hosts = $derived(gates(cloud));

  const draftOf = (one?: Fetched) => ({
    zone: one?.zone ?? "",
    hosts: one ? one.hosts.map(({ host }) => host) : gates(cloud).slice(0, 1).map(({ id }) => id),
    from: one?.from.join("\n") ?? "",
    keys: one ? keptKeys(one.keys) : [freshKey()],
  });
  const form = new Form(
    () => (copy ? `how ${copy.zone} is fetched` : "the new zone"),
    () => copy && draftOf(copy),
    () => draftOf(),
    save,
    () => copy && cloud.revisions[copy.id],
  );
  if (untrack(() => !copy && typed)) form.draft.zone = untrack(() => typed);
  const draft = $derived(form.draft);
  $effect(() => {
    if (!copy) typed = draft.zone;
  });

  async function save(): Promise<boolean> {
    const body = { zone: tidy(draft.zone), hosts: $state.snapshot(draft.hosts), from: lines(draft.from), keys: draft.keys.map(keyBody) };
    const answer = await form.attempt(() =>
      copy
        ? api.PUT("/api/v1/copies/{id}", { params: { path: { id: copy.id }, header: match(form.revision) }, body })
        : api.POST("/api/v1/copies", { body }),
    );
    if (!answer) {
      reveal();
      await tick();
      element?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return false;
    }
    form.settle();
    // First of all: they are in this answer and nowhere else.
    if (answer.data) handKeys(body.zone, answering(answer.data.copy), answer.data.secrets);
    await done(copy ? undefined : body.zone);
    return true;
  }

  async function remove() {
    if (!copy) return;
    const { id, zone } = copy;
    if (!confirm(`Take ${zone} out? Your hosts do not answer for it any more. Take them out of its name servers where it is managed first.`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/copies/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }

  const first = (node: HTMLElement) => {
    if (untrack(() => !copy)) node.querySelector("input")?.focus();
  };
</script>

<form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
  <fieldset class:reading={!editable} disabled={!editable || form.busy}>
    {#if !copy}
      <div {@attach first}>
        <Field label="Domain" error={form.at("zone")} hint="The whole zone, as it is called where it is managed.">
          {#snippet children(at)}
            <input {...at} bind:value={draft.zone} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="example.org" />
          {/snippet}
        </Field>
      </div>
    {/if}

    <Field label="Fetched from" error={form.at("from")} hint="Addresses of the name servers where it is managed, one per line. They alone may say that it is new.">
      {#snippet children(at)}
        <textarea {...at} bind:value={draft.from} rows="2" spellcheck="false" autocapitalize="off" placeholder="203.0.113.7"></textarea>
      {/snippet}
    </Field>

    <div class="hosts" role="group" aria-labelledby="{uid}-who">
      <strong id="{uid}-who">Hosts that answer for it</strong>
      {#each hosts as host (host.id)}
        <label class="check">
          <input type="checkbox" value={host.id} bind:group={draft.hosts} aria-invalid={form.at("hosts") ? "true" : undefined} />
          <span>{host.name} <small>{addressesOf(cloud, host).join(" · ")}{host.changing ? " · changes" : ""}</small></span>
        </label>
      {/each}
      {#if form.at("hosts")}<p class="error">{form.at("hosts")}</p>{/if}
    </div>

    <Keys
      bind:keys={draft.keys}
      at={(field) => form.at(field)}
      without="Without a key, whoever has one of the addresses is believed, and an address can be forged or given to others."
      change={copy ? "To change it without a gap: add the next one, enter it there, and take this one out once the next one is used there." : undefined}
    />
  </fieldset>
</form>

{#if editable}
  <Foot
    form="{uid}-form"
    fresh={!copy}
    changed={form.changed}
    busy={form.busy}
    problem={form.besides("hosts", "from", "keys", ...(copy ? [] : ["zone"]))}
    undo={() => form.undo()}
    {remove}
    cancel={() => (form.undo(), close())}
  />
{/if}

<style>
  form {
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
    margin: 0;
  }
  .hosts {
    display: grid;
    gap: 0.5rem;
  }
</style>
