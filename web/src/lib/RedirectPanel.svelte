<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one redirect, as it is or a new one: names that lead to a web address elsewhere. Made anew for every one. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type Selection } from "./api";
  import Check from "./Check.svelte";
  import { Form, toWrong } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import More from "./More.svelte";
  import WebState from "./WebState.svelte";
  import { certified, gates, leads, match } from "./zones";

  let {
    cloud,
    id,
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    /** None: a new one. */
    id: string | null;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  const listed = (text: string) => text.split(/[\s,;]+/).filter(Boolean);

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  const redirect = $derived(cloud.redirects.find((one) => one.id === id));
  const editable = $derived(cloud.me.role !== "viewer");
  const through = $derived(gates(cloud));
  const form = new Form(
    () => (redirect ? `the redirect of ${redirect.names[0]}` : "the new redirect"),
    () => redirect && { names: redirect.names.join("\n"), target: redirect.target, host: redirect.host, path: redirect.path, permanent: redirect.permanent },
    () => ({ names: "", target: "", host: gates(cloud)[0]?.id ?? "", path: true, permanent: false }),
    save,
    () => (id ? cloud.revisions[id] : undefined),
  );
  const draft = $derived(form.draft);
  // What the path is about, with what is typed already.
  const example = $derived(listed(draft.names)[0] ?? "www.example.org");
  const there = $derived(draft.target.trim().replace(/^[a-z]*:\/\//i, "").replace(/[/?#]*$/, "") || "www.example.com");

  // Said here at once; whether a name is one, the server knows.
  let tried = $state(false);
  const nameless = $derived(tried && !listed(draft.names).length ? "It needs a name, such as example.org." : "");
  const nowhere = $derived(tried && !draft.target.trim() ? "It needs an address to lead to." : "");

  async function save(): Promise<boolean> {
    tried = true;
    const target = draft.target.trim();
    const answer = !nameless && !nowhere && (await form.attempt(() => {
      const body = {
        names: listed(draft.names),
        // Without anything in front, the safe one is meant.
        target: target && !/^[a-z]*:/i.test(target) ? `https://${target}` : target,
        host: draft.host,
        path: draft.path,
        permanent: draft.permanent,
      };
      return id
        ? api.PUT("/api/v1/redirects/{id}", { params: { path: { id }, header: match(form.revision) }, body })
        : api.POST("/api/v1/redirects", { body });
    }));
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
    if (!id || !redirect || !confirm(`Remove this redirect? ${redirect.names.join(", ")} will not lead to ${redirect.target} any more.`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/redirects/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }

  const first = (node: HTMLElement) => untrack(() => void (id || node.querySelector<HTMLElement>("textarea")?.focus()));
</script>

<header>
  <h2 class:name={redirect}>{redirect ? redirect.names[0] : "New redirect"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

<form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())} {@attach first}>
  <fieldset class:reading={!editable} disabled={!editable || form.busy || !through.length}>
    <Field label="Names" error={nameless || form.at("names")} hint="One per line, such as a domain and the same with www.">
      {#snippet children(at)}
        <textarea {...at} bind:value={draft.names} rows="3" spellcheck="false" autocapitalize="off" placeholder={"example.org\nwww.example.org"}></textarea>
      {/snippet}
    </Field>
    <Field label="Leads to" error={nowhere || form.at("target")}>
      {#snippet children(at)}
        <input {...at} bind:value={draft.target} maxlength="2048" inputmode="url" spellcheck="false" autocapitalize="off" placeholder="https://www.example.com" />
      {/snippet}
    </Field>
    {#if through.length > 1 || (draft.host && !through.some((gate) => gate.id === draft.host))}
      <Field label="Through" error={form.at("host")}>
        {#snippet children(at)}
          <select {...at} bind:value={draft.host}>
            {#each through as gate (gate.id)}<option value={gate.id}>{gate.name}</option>{/each}
          </select>
        {/snippet}
      </Field>
    {/if}
    <label class="check">
      <input type="checkbox" bind:checked={draft.path} />
      <span>Keep the path <small>{example}/a then leads to {there}/a, else to {there}.</small></span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={draft.permanent} />
      <span>Permanent <small>Browsers remember it for long, even after it is changed here.</small></span>
    </label>
  </fieldset>
</form>
{#if !through.length}<p>It needs a host that everybody reaches, such as a gateway. Add one first.</p>{/if}

{#if redirect}
  <div class="web" class:one={redirect.web.length === 1}>
    {#if redirect.web.length === 1}
      <WebState {cloud} way={redirect.web[0]!} {select} />
    {:else}
      {#each redirect.web as way (way.name)}
        <More title={way.name} says={leads(way).says} wrong={[leads(way), certified(way)].some(({ state }) => state === "problem")}>
          <WebState {cloud} {way} {select} />
        </More>
      {/each}
    {/if}
    <Check kind="redirects" name={redirect.id} checked={redirect.web[0]?.dns.checked_ms} {done} />
  </div>
{/if}

{#if editable}
  <Foot
    form="{uid}-form"
    fresh={!id}
    changed={form.changed}
    busy={form.busy || !through.length}
    problem={nameless || nowhere ? "" : form.besides("names", "target", "host")}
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
  /* Its name, as it was given. */
  h2.name::first-letter {
    text-transform: none;
  }
  .web {
    display: grid;
    gap: 1.1rem;
    margin: 1.5rem 0 1rem;
  }
  .one {
    padding-top: 1rem;
    border-top: 1px solid var(--border);
  }
</style>
