<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One record of a zone, or a new one. Made anew for every one. -->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type Cloud } from "./api";
  import { Form } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { TYPES, draftOf, fresh, wanted } from "./records";
  import { match, short, whole } from "./zones";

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
    zone: string;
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
  let tried = $state(false);
  const record = $derived(cloud.records.find((record) => record.id === id));
  const form = new Form(
    () => (record ? `the record ${short(record.name, zone)}` : `the new record in ${zone}`),
    () => record && draftOf(record, zone),
    fresh,
    save,
    () => cloud.revisions[id],
  );
  const draft = $derived(form.draft);
  const said = $derived(wanted(draft));
  const wrong = $derived(tried && typeof said === "string" ? said : undefined);
  const LABELS: Record<string, string> = { A: "Address", AAAA: "Address", CAA: "Authority", TXT: "Text", TLSA: "Which one" };
  const EXAMPLES: Record<string, string> = { A: "203.0.113.7", AAAA: "2001:db8::7", CAA: "letsencrypt.org", NS: "ns.example.net" };

  async function save(): Promise<boolean> {
    tried = true;
    const answer =
      typeof said !== "string" &&
      (await form.attempt(() => {
        const body = { name: whole(draft.name, zone), data: said };
        const params = { path: { id }, header: match(form.revision) };
        return id ? api.PUT("/api/v1/records/{id}", { params, body }) : api.POST("/api/v1/records", { body });
      }));
    if (!answer) {
      reveal();
      await tick();
      element?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return false;
    }
    form.settle();
    await done();
    close();
    return true;
  }

  async function remove() {
    if (!confirm(`Take this record out of ${zone}?`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/records/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }

  const first = (node: HTMLElement) => untrack(() => node.querySelector<HTMLElement>("input, select")?.focus());
</script>

<button class="link" onclick={back}>‹ All records</button>

<form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
  <fieldset disabled={form.busy}>
    <div {@attach first}>
      <Field label="Name" error={form.at("name")} hint="@ for {zone} itself, * for every name that has nothing of its own.">
        {#snippet children(at)}
          <input {...at} bind:value={draft.name} maxlength="253" spellcheck="false" autocapitalize="off" placeholder={draft.type === "TLSA" ? "_25._tcp.mail" : "@"} />
        {/snippet}
      </Field>
    </div>
    <Field label="Type" hint={draft.type === "NS" ? "For a name below, that one is handed on. With the name @, it answers for the whole zone beside your hosts." : undefined}>
      {#snippet children(at)}
        <select {...at} bind:value={draft.type}>
          {#each Object.entries(TYPES) as [type, label] (type)}<option value={type}>{type} – {label}</option>{/each}
        </select>
      {/snippet}
    </Field>
    {#if draft.type === "MX"}
      <Field label="Preference" hint="Lower ones are tried first.">
        {#snippet children(at)}<input {...at} type="number" bind:value={draft.preference} min="0" max="65535" />{/snippet}
      </Field>
    {:else if draft.type === "SRV"}
      <div class="triple">
        <Field label="Priority">{#snippet children(at)}<input {...at} type="number" bind:value={draft.priority} min="0" max="65535" />{/snippet}</Field>
        <Field label="Weight">{#snippet children(at)}<input {...at} type="number" bind:value={draft.weight} min="0" max="65535" />{/snippet}</Field>
        <Field label="Port">{#snippet children(at)}<input {...at} type="number" bind:value={draft.port} min="0" max="65535" />{/snippet}</Field>
      </div>
    {:else if draft.type === "CAA"}
      <Field label="About">
        {#snippet children(at)}
          <select {...at} bind:value={draft.tag}>
            <option value="issue">issue: who may make certificates</option>
            <option value="issuewild">issuewild: who may for all names below</option>
            <option value="iodef">iodef: where to report others</option>
          </select>
        {/snippet}
      </Field>
    {/if}
    <Field
      label={LABELS[draft.type] ?? "Leads to"}
      error={wrong ?? form.at("data")}
      hint={draft.type === "TLSA"
        ? `It counts once the entry for DNSSEC is made above ${zone}. Mail servers that go by it deliver nothing while it is wrong: before the server gets another key, add that one here too.`
        : undefined}
    >
      {#snippet children(at)}
        {#if draft.type === "TXT" || draft.type === "TLSA"}
          <textarea
            {...at}
            bind:value={draft.to}
            rows="4"
            maxlength="4000"
            spellcheck="false"
            autocapitalize="off"
            placeholder={draft.type === "TXT" ? "v=spf1 mx -all" : "3 1 1 and the SHA-256 of the public key"}
          ></textarea>
        {:else}
          <input {...at} bind:value={draft.to} maxlength="255" spellcheck="false" autocapitalize="off" placeholder={EXAMPLES[draft.type] ?? "mail.example.org"} />
        {/if}
      {/snippet}
    </Field>
  </fieldset>
</form>

<Foot
  form="{uid}-form"
  fresh={!id}
  changed={form.changed}
  busy={form.busy}
  problem={form.besides("name", "data")}
  undo={() => (form.undo(), (tried = false))}
  {remove}
  cancel={close}
/>

<style>
  form {
    padding-bottom: 1rem;
  }
  fieldset {
    margin: 0;
  }
  .triple {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0.6rem;
  }
</style>
