<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Somebody elsewhere who may fetch a zone, or somebody new: from where, whom to tell, and the keys they show. Made anew for every one. -->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type Cloud, type Transfer, type Zone } from "./api";
  import { Form } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { freshKey, keptKeys, keyBody, lines } from "./keys";
  import Keys from "./Keys.svelte";
  import { hand } from "./handed.svelte";
  import { match } from "./zones";

  let {
    cloud,
    zone,
    id,
    done,
    reveal,
    back,
    close,
  }: {
    cloud: Cloud;
    zone: Zone;
    /** Empty: a new one. */
    id: string;
    done: () => Promise<void>;
    reveal: () => void;
    /** To the list, if nothing typed is lost by it. */
    back: () => void;
    close: () => void;
  } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  const transfer = $derived(cloud.transfers.find((transfer) => transfer.id === id));

  const draftOf = (one?: Transfer) => ({
    name: one?.name ?? "",
    addresses: one?.addresses.join("\n") ?? "",
    notify: one?.notify.join("\n") ?? "",
    keys: one ? keptKeys(one.keys) : [freshKey()],
  });

  const form = new Form(
    () => (transfer ? `who may fetch ${zone.name}: ${transfer.name}` : `who else may fetch ${zone.name}`),
    () => transfer && draftOf(transfer),
    () => draftOf(),
    save,
    () => cloud.revisions[id],
  );
  const draft = $derived(form.draft);

  async function save(): Promise<boolean> {
    const body = {
      zone: zone.name,
      name: draft.name.trim(),
      addresses: lines(draft.addresses),
      notify: lines(draft.notify),
      keys: draft.keys.map(keyBody),
    };
    const params = { path: { id }, header: match(form.revision) };
    const answer = await form.attempt(() => (id ? api.PUT("/api/v1/transfers/{id}", { params, body }) : api.POST("/api/v1/transfers", { body })));
    if (!answer) {
      reveal();
      await tick();
      element?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return false;
    }
    form.settle();
    // First of all: they are in this answer and nowhere else.
    const addresses = [...new Set(zone.servers.flatMap(({ address, ipv6 }) => (ipv6 ? [address, ipv6] : [address])))];
    hand({ zone: zone.name, label: "Fetched from", also: "primary, master", addresses, secrets: answer.data?.secrets ?? [] });
    close();
    await done();
    return true;
  }

  async function remove() {
    if (!confirm(`Let ${transfer?.name ?? "them"} fetch ${zone.name} no longer? What they have they keep, until its signatures end. Take their records NS out first.`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/transfers/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }

  const first = (node: HTMLElement) => {
    if (untrack(() => !id)) node.querySelector("input")?.focus();
  };
</script>

<button class="link" onclick={back}>‹ All who may fetch it</button>

<form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
  <fieldset disabled={form.busy}>
    <div {@attach first}>
      <Field label="Who" error={form.at("name")} hint={id ? undefined : "What to call them, such as the name of their company."}>
        {#snippet children(at)}<input {...at} bind:value={draft.name} maxlength="100" placeholder="Registrar" />{/snippet}
      </Field>
    </div>

    <Keys
      bind:keys={draft.keys}
      at={(field) => form.at(field)}
      without="Without a key, whoever has one of the addresses gets the whole zone, and an address can be forged or given to others."
      change={id ? "To change it without a gap: add the next one, enter it there, and take this one out once the zone still arrives." : undefined}
    />

    <Field
      label="Fetched from"
      error={form.at("addresses")}
      hint={draft.keys.length ? "Addresses, one per line. Empty: from everywhere, with the key." : "Addresses, one per line. Needed, as there is no key."}
    >
      {#snippet children(at)}
        <textarea {...at} bind:value={draft.addresses} rows="2" spellcheck="false" autocapitalize="off" placeholder="203.0.113.7"></textarea>
      {/snippet}
    </Field>
    <Field label="Told of changes" error={form.at("notify")} hint="Addresses, one per line. Empty: they look by themselves, after an hour at most.">
      {#snippet children(at)}
        <textarea {...at} bind:value={draft.notify} rows="2" spellcheck="false" autocapitalize="off" placeholder="203.0.113.7"></textarea>
      {/snippet}
    </Field>
    <small>Once they answer for the zone, add a record NS with the name @ for each of their name servers.</small>
  </fieldset>
</form>

<Foot form="{uid}-form" fresh={!id} changed={form.changed} busy={form.busy} problem={form.besides("name", "addresses", "notify", "keys")} undo={() => form.undo()} {remove} cancel={close} />

<style>
  form {
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
    margin: 0;
  }
</style>
