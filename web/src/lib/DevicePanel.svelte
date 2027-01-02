<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of a device somebody gets in with: what it is called and where it gets; or a new one, whose key is made here. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type Selection } from "./api";
  import Copy from "./Copy.svelte";
  import { Form, toWrong } from "./drafts.svelte";
  import { enroll } from "./enrolled.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import More from "./More.svelte";
  import { nameOf, services } from "./rules";
  import { entering, lacking, pair, routes, rulesOf } from "./vpn";
  import { match } from "./zones";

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

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  let tried = $state(false);
  const admin = $derived(cloud.me.role === "admin");
  const device = $derived(cloud.devices.find((one) => one.id === id));
  const rules = $derived(id ? rulesOf(cloud, id) : []);
  const form = new Form(
    () => device?.name ?? "the new device",
    () => device && { name: device.name },
    () => ({ name: "" }),
    save,
    () => cloud.revisions[id ?? ""],
  );
  const draft = $derived(form.draft);
  const unnamed = $derived(tried && !draft.name.trim() ? "It needs a name." : undefined);

  async function save(): Promise<boolean> {
    tried = true;
    const name = draft.name.trim();
    const keys = id ? undefined : pair();
    const answer = name
      ? await form.attempt(() =>
          keys
            ? api.POST("/api/v1/devices", { body: { name, key: keys.public } })
            : api.PUT("/api/v1/devices/{id}", { params: { path: { id: id! }, header: match(form.revision) }, body: { name } }),
        )
      : undefined;
    if (!answer?.data) {
      await toWrong(element);
      return false;
    }
    form.settle();
    if (keys) enroll({ id: answer.data.id, name: answer.data.name, secret: keys.secret });
    await done(keys && answer.data.id);
    return true;
  }

  async function remove() {
    const gone = rules.length === 1 ? " One rule goes with it." : rules.length ? ` ${rules.length} rules go with it.` : "";
    const lost = "If it was lost, also end the sessions of whoever had it, where they sign in: its browser may still be signed in.";
    if (!confirm(`Remove ${device!.name}? Its key is worth nothing then: once its host has let go of it, usually within twenty seconds, it does not get in any more.${gone}\n\n${lost}`)) return;
    const params = { path: { id: id! }, header: match(form.revision) };
    if (!(await form.attempt(() => api.DELETE("/api/v1/devices/{id}", { params })))) return;
    close();
    await done();
  }

  // What its configuration sends into the link, as the rules are now.
  let line = $state("");
  const asks = $derived(device ? JSON.stringify([device.id, cloud.vpn?.host, device.routes]) : "");
  $effect(() => {
    if (!asks) return;
    const mine = untrack(() => id!);
    let old = false;
    api.GET("/api/v1/devices/{id}/setup", { params: { path: { id: mine } } }).then(
      ({ data }) => old || (line = routes(data?.systems[0]?.configuration ?? "")),
      () => old || (line = ""),
    );
    return () => (old = true);
  });

  const first = (node: HTMLElement) => {
    if (!untrack(() => id)) node.querySelector<HTMLElement>("input")?.focus();
  };
</script>

<header>
  <h2 class:name={id}>{id ? (device?.name ?? "") : "New device"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

<form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
  {#if !id}<p>A laptop or a phone that gets to the designer from everywhere, over WireGuard. Its key is made in this browser; what to do at the device comes next.</p>{/if}
  {#if !id && cloud.vpn && entering(cloud.vpn).state !== "online"}
    <p class="hint">{cloud.vpn.lacks ? lacking(cloud, cloud.vpn) : "The designer has no certificate for devices yet."} It can be added already, and gets in once that is settled.</p>
  {/if}
  <fieldset class:reading={!admin} disabled={!admin || form.busy}>
    <div {@attach first}>
      <Field label="Name" error={unnamed ?? form.at("name")} hint={id ? undefined : "Whose it is and what, such as Ada’s MacBook."}>
        {#snippet children(at)}<input {...at} bind:value={draft.name} maxlength="63" />{/snippet}
      </Field>
    </div>
  </fieldset>
</form>

{#if device}
  <section>
    <h3>Where it gets</h3>
    <ul>
      <li><span>The designer</span> <small>with a login</small></li>
      {#each rules as rule (rule.id)}
        <li>
          <button class="link" onclick={() => select({ kind: "rule", id: rule.id })}>{rule.to.kind === "network" ? "All of " : ""}{nameOf(cloud, rule.to)}</button>
          <small>{services(rule)}{rule.note ? ` · ${rule.note}` : ""}</small>
        </li>
      {/each}
    </ul>
    {#if admin}<button onclick={() => select({ kind: "rule", id: null, from: { kind: "device", id: device.id } })}>Let it reach more</button>{/if}
    {#if device?.routes.length && line}
      <p>After a new rule, the device needs this in place of the allowed IPs it has. It is entered there, by hand: uflosc does not have its key.</p>
      <Copy text={line} what="the line" />
    {/if}
  </section>
  <More title="Address and key" says={device.address}>
    <dl>
      <dt>Address</dt>
      <dd>{device.address}</dd>
      <dt>Public key</dt>
      <dd><code>{device.key}</code></dd>
    </dl>
  </More>
{/if}
{#if admin}
  <Foot
    form="{uid}-form"
    fresh={!id}
    changed={form.changed}
    busy={form.busy}
    problem={unnamed ? "" : form.besides("name")}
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
  /* The name, as it was given. */
  h2.name::first-letter {
    text-transform: none;
  }
  form {
    display: grid;
    gap: 1.1rem;
    margin-top: 0.8rem;
    padding-bottom: 1.1rem;
  }
  form > p {
    margin: 0;
  }
  fieldset {
    margin: 0;
  }
  .hint {
    color: var(--muted-text);
  }
  section {
    display: grid;
    gap: 0.6rem;
    justify-items: start;
    padding-bottom: 1.1rem;
  }
  section > :global(.copy) {
    width: 100%;
    box-sizing: border-box;
  }
  h3,
  section p {
    margin: 0;
  }
  ul {
    width: 100%;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.5rem;
    align-items: baseline;
    padding: 0.2rem 0;
  }
  dd {
    overflow-wrap: anywhere;
  }
</style>
