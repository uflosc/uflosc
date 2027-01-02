<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A name at a provider elsewhere that follows a host, or a new one: whom the host tells, and how. Made anew for every one. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, when, type Announced, type Cloud } from "./api";
  import { Form, toWrong } from "./drafts.svelte";
  import Fact from "./Fact.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { handKeys } from "./handed.svelte";
  import { freshKey, keptKeys, keyBody } from "./keys";
  import Keys from "./Keys.svelte";
  import { sentence } from "./messages";
  import { match, taken, tidy } from "./zones";

  let {
    cloud,
    host,
    id,
    done,
    reveal,
    back,
    close,
  }: {
    cloud: Cloud;
    host: string;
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
  const told = $derived(cloud.announcements.find((one) => one.id === id));

  const draftOf = (one?: Announced) => ({
    name: one?.name ?? "",
    how: one?.dns ? ("dns" as const) : ("web" as const),
    url: one?.web?.url ?? "",
    user: one?.web?.user ?? "",
    password: "",
    server: one?.dns?.server ?? "",
    zone: one?.dns?.zone ?? "",
    keys: one?.dns ? keptKeys([one.dns.key]) : [freshKey()],
  });
  type Draft = Omit<ReturnType<typeof draftOf>, "how"> & { how: "web" | "dns" };
  const form = new Form<Draft>(
    () => told?.name ?? "the name at a provider",
    () => told && draftOf(told),
    draftOf,
    save,
    () => cloud.revisions[id],
  );
  const draft = $derived(form.draft);
  // The one that is there goes on for the same user at the same address only.
  const keeps = $derived(!!told?.web && draft.url.trim() === told.web.url && draft.user.trim() === told.web.user);

  // What is missing, said all at once; the rest is for the server to judge.
  let tried = $state(false);
  const missing = $derived.by((): Record<string, string> => {
    if (!tried) return {};
    const wanted =
      draft.how === "web"
        ? {
            "web.url": !draft.url.trim().startsWith("https://") && "It needs the address the provider says, with https://.",
            "web.user": !draft.user.trim() && "It needs the user name you have there.",
            "web.password": !draft.password && !keeps && (told?.web ? "Another user or address needs the password again." : "It needs the password you have there."),
          }
        : {
            "dns.server": !draft.server.trim() && "It needs the name server that takes the updates.",
            "dns.zone": !draft.zone.trim() && "It needs the zone the name is in.",
          };
    const name = tidy(draft.name);
    const own = cloud.zones.find((zone) => name === zone.name || name.endsWith(`.${zone.name}`));
    const all = {
      name: !name ? "It needs a name, such as home.example.net." : own && `Your hosts answer for ${own.name} themselves: names in it need no provider.`,
      ...wanted,
    };
    return Object.fromEntries(Object.entries(all).flatMap(([field, text]) => (text ? [[field, text]] : [])));
  });
  const at = (field: string) => missing[field] ?? form.at(field);

  const bodyOf = (draft: Draft) => ({
    host,
    name: tidy(draft.name),
    ...(draft.how === "web"
      ? { web: { url: draft.url.trim(), user: draft.user.trim(), password: draft.password || null } }
      : { dns: { server: tidy(draft.server), zone: tidy(draft.zone), key: keyBody(draft.keys[0]!) } }),
  });
  const send = (body: ReturnType<typeof bodyOf>) =>
    form.attempt(() =>
      id
        ? api.PUT("/api/v1/announcements/{id}", { params: { path: { id }, header: match(form.revision) }, body })
        : api.POST("/api/v1/announcements", { body }),
    );

  async function save(): Promise<boolean> {
    tried = true;
    const body = bodyOf(draft);
    const answer = !Object.keys(missing).length && (await send(body));
    if (!answer) {
      reveal();
      await toWrong(element);
      return false;
    }
    form.settle();
    tried = false;
    // First of all: they are in this answer and nowhere else.
    if ("dns" in body) handKeys(body.dns.zone, { label: "Name it may change", addresses: [body.name] }, answer.data?.secrets ?? []);
    close();
    await done();
    return true;
  }

  /** As it is, once more: after a refusal nobody is told until somebody asks for it. */
  async function again() {
    if (told && (await send(bodyOf(draftOf(told))))) await done();
  }

  async function remove() {
    if (!confirm(`Tell nobody any more where ${told?.name ?? "it"} is? What the provider was told last stays there.`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/announcements/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }

  const first = (node: HTMLElement) => {
    if (untrack(() => !id)) node.querySelector("input")?.focus();
  };
</script>

<button class="link" onclick={back}>‹ All names at providers</button>

{#if told}
  {@const { state, title } = taken(told)}
  <Fact {state} {title}>
    {#if told.problem}<p class="error">{sentence(told.problem)}</p>{/if}
    {#if told.told_ms}<small>Since {when(told.told_ms)}.</small>{/if}
    {#if told.stopped}
      <p>It is not told again by itself.</p>
      {#if !form.changed}<button onclick={again} disabled={form.busy}>Try again</button>{/if}
    {/if}
  </Fact>
{/if}

<form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
  <fieldset disabled={form.busy}>
    <div {@attach first}>
      <Field label="Name" error={at("name")} hint="The whole name, as the provider knows it.">
        {#snippet children(field)}
          <input {...field} bind:value={draft.name} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="home.example.net" />
        {/snippet}
      </Field>
    </div>

    <div class="choice" role="group" aria-label="How the provider is told">
      <button type="button" aria-pressed={draft.how === "web"} onclick={() => (draft.how = "web")}>Over the web</button>
      <button type="button" aria-pressed={draft.how === "dns"} onclick={() => (draft.how = "dns")}>By an update of DNS</button>
    </div>

    {#if draft.how === "web"}
      <Field label="Address to report at" error={at("web.url")} hint="As the provider says it, up to the question mark (dyndns2).">
        {#snippet children(field)}
          <input {...field} bind:value={draft.url} type="url" maxlength="255" spellcheck="false" autocapitalize="off" placeholder="https://dyn.example.net/nic/update" />
        {/snippet}
      </Field>
      <Field label="User" error={at("web.user")}>
        {#snippet children(field)}<input {...field} bind:value={draft.user} maxlength="255" autocomplete="off" spellcheck="false" autocapitalize="off" />{/snippet}
      </Field>
      <Field label="Password" error={at("web.password")} hint={keeps ? "Empty: it stays as it is." : "It is kept encrypted and not shown again."}>
        {#snippet children(field)}<input {...field} bind:value={draft.password} type="password" maxlength="1000" autocomplete="new-password" />{/snippet}
      </Field>
    {:else}
      <Field label="Name server" error={at("dns.server")} hint="It takes the updates: its address or its name.">
        {#snippet children(field)}
          <input {...field} bind:value={draft.server} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="203.0.113.5" />
        {/snippet}
      </Field>
      <Field label="Zone" error={at("dns.zone")} hint="The one the name is in. Other addresses of the name are taken out.">
        {#snippet children(field)}
          <input {...field} bind:value={draft.zone} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="example.net" />
        {/snippet}
      </Field>
      <Keys bind:keys={draft.keys} one at={(field) => at(field.replace("keys.0", "dns.key"))} />
    {/if}
  </fieldset>
</form>

<Foot
  form="{uid}-form"
  fresh={!id}
  changed={form.changed}
  busy={form.busy}
  problem={form.besides("name", ...(draft.how === "web" ? ["web.url", "web.user", "web.password"] : ["dns.server", "dns.zone", "dns.key.name", "dns.key.secret"]))}
  undo={() => (form.undo(), (tried = false))}
  {remove}
  cancel={close}
/>

<style>
  form {
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
    margin: 0;
  }
  .choice {
    justify-self: start;
  }
</style>
