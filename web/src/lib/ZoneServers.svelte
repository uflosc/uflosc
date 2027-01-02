<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Which hosts answer for a zone, and what they are called in it. For a new zone, its name as well. -->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { Cloud, Host, Zone } from "./api";
  import { Form } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { addressesOf, answers, gates, recordsIn, short, tidy, transfersOf, zoneNames } from "./zones";

  let {
    cloud,
    zone,
    done,
    close,
    reveal,
    typed = $bindable(""),
  }: {
    cloud: Cloud;
    /** None: a new one. */
    zone?: Zone;
    done: (created?: string) => Promise<void>;
    close: () => void;
    /** Shows this, if something in it is wrong. */
    reveal: () => void;
    /** The name of a new one, as far as it was typed. */
    typed?: string;
  } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  let tried = $state(false);
  const editable = $derived(cloud.me.role === "admin");

  type Draft = { name: string; hosts: Record<string, { on: boolean; names: string }> };
  const split = (names: string) => names.split(/[\s,]+/).filter(Boolean);
  const list = (those: (Host | { host: Host })[]) => those.map((one) => ("host" in one ? one.host : one).name).join(" and ");
  const able = $derived(gates(cloud));

  const draftOf = (zone: string): Draft => ({
    name: zone,
    hosts: Object.fromEntries(
      able.map((host) => [host.id, { on: host.zones.includes(zone), names: host.name_servers?.[zone]?.join(" ") ?? "" }]),
    ),
  });
  function fresh(): Draft {
    const draft = draftOf("");
    if (able[0]) draft.hosts[able[0].id]!.on = true;
    return draft;
  }

  const form = new Form<Draft>(
    () => (zone ? `the name servers of ${zone.name}` : "the new zone"),
    () => zone && draftOf(zone.name),
    fresh,
    save,
  );
  if (untrack(() => !zone && typed)) form.draft.name = untrack(() => typed);
  const draft = $derived(form.draft);
  $effect(() => {
    if (!zone) typed = draft.name;
  });
  // A host that came since the form was opened is not in it yet.
  const hosts = $derived(able.filter(({ id }) => draft.hosts[id]));
  const chosen = $derived(hosts.filter(({ id }) => draft.hosts[id]!.on));
  const name = $derived(zone?.name ?? tidy(draft.name));
  // A new zone that some of its hosts have already: saving goes on with the others.
  let begun = $state("");
  const taken = $derived(!zone && name !== begun && zoneNames(cloud).includes(name));
  const unnamed = $derived(tried && !zone && (!name ? "It needs a name." : taken ? "This zone is here already." : undefined));
  const nobody = $derived(tried && !chosen.length);
  // Where what the server says about a host's names belongs.
  let refused = $state("");
  // Each host is written by itself: how far it came before one was refused.
  let half = $state("");

  const usual = (host: Host) => {
    const own = !host.name_servers?.[name]?.length && zone?.servers.find((server) => server.host === host.id);
    return own ? short(own.name, name) : "the usual name";
  };

  async function wrong() {
    reveal();
    await tick();
    element?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
    return false;
  }

  async function save(): Promise<boolean> {
    tried = true;
    refused = "";
    half = "";
    if ((!zone && (!name || taken)) || !chosen.length) return wrong();
    const before = cloud.hosts;
    // Those that are new to it first: the last one that leaves would take the zone with it.
    const todo = hosts
      .map((host) => {
        const { on, names } = draft.hosts[host.id]!;
        const [had, called] = [host.zones.includes(name), host.name_servers?.[name] ?? []];
        const same = had === on && (!on || split(names).join() === called.join());
        return { host, names: on ? split(names) : null, same };
      })
      .filter(({ same }) => !same)
      .sort((a, b) => Number(!a.names) - Number(!b.names));
    for (const [at, { host, names }] of todo.entries()) {
      const now = before.find(({ id }) => id === host.id) ?? host;
      if (await form.attempt(() => answers(cloud, now, name, names))) continue;
      refused = host.id;
      if (at) half = `Saved at ${list(todo.slice(0, at))}, not yet at ${list(todo.slice(at))}. Save it again to go on.`;
      if (at && !zone) begun = name;
      // What was written before it stays, and shows.
      await done();
      return wrong();
    }
    form.settle();
    tried = false;
    await done(zone ? undefined : name);
    return true;
  }

  async function remove() {
    if (!zone) return;
    const records = recordsIn(cloud, zone.name).length;
    if (records) {
      form.problem = `There ${records === 1 ? "is 1 record" : `are ${records} records`} in it: take ${records === 1 ? "it" : "them"} out first.`;
      return;
    }
    const others = transfersOf(cloud, zone.name);
    if (others.length) {
      form.problem = `${others.map(({ name }) => name).join(" and ")} may still fetch it: take that out under Transfers first.`;
      return;
    }
    const above = zone.delegation.state === "right" ? " Take its entries out above first, the one for DNSSEC before the others." : "";
    if (!confirm(`Take ${zone.name} out? Your hosts answer for nothing in it any more.${above}`)) return;
    const those = cloud.hosts.filter((host) => host.zones.includes(zone.name));
    half = "";
    for (const [at, host] of those.entries()) {
      if (await form.attempt(() => answers(cloud, host, zone.name, null))) continue;
      if (at) half = `Taken out at ${list(those.slice(0, at))}, not yet at ${list(those.slice(at))}.`;
      return void done();
    }
    close();
    await done();
  }

  const first = (node: HTMLElement) => {
    if (untrack(() => !zone)) node.querySelector("input")?.focus();
  };
</script>

{#if !able.length}
  <p class="none">A zone needs a host that everybody reaches, such as a gateway. Add one on the page <a href="#hosts">Hosts</a> first, with its address.</p>
{:else}
  <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
    <fieldset class:reading={!editable} disabled={!editable || form.busy}>
      {#if !zone}
        <div {@attach first}>
          <Field label="Domain" error={unnamed || undefined} hint="The whole one, or one below it that you hand over, such as cloud.example.org.">
            {#snippet children(at)}
              <input {...at} bind:value={draft.name} readonly={!!begun} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="example.org" />
            {/snippet}
          </Field>
        </div>
      {/if}
      <div class="hosts" role="group" aria-labelledby="{uid}-who">
        <strong id="{uid}-who">Hosts that answer for it</strong>
        {#each hosts as host (host.id)}
          {@const own = draft.hosts[host.id]!}
          <div class="host">
            <label class="check">
              <input type="checkbox" bind:checked={own.on} aria-invalid={nobody ? "true" : undefined} />
              <span>{host.name} <small>{addressesOf(cloud, host).join(" · ")}{host.changing ? " · changes" : ""}</small></span>
            </label>
            {#if own.on}
              <Field label="Its names there" error={refused === host.id ? form.at("name_servers") : undefined}>
                {#snippet children(at)}
                  <input {...at} bind:value={own.names} maxlength="300" spellcheck="false" autocapitalize="off" placeholder={usual(host)} />
                {/snippet}
              </Field>
            {/if}
          </div>
        {/each}
        {#if nobody}<p class="error">At least one has to answer.{zone ? " To take the zone out, use Remove." : ""}</p>{/if}
        <small>
          Empty for the usual name. Two, such as <code>ns1 ns2</code>, for a registrar that asks for two: both lead to the same host, so they are down
          together. With a second host the zone is found while one is down.
        </small>
      </div>
      {#if zone?.foreign.length}
        <div class="hosts">
          <strong>Elsewhere</strong>
          {#each zone.foreign as { name } (name)}<span>{name}</span>{/each}
          <small>They are records NS with the name @, under <em>Records</em>.</small>
        </div>
      {/if}
      {#if half}
        <p role="status"><strong>{half}</strong></p>
      {/if}
      {#if zone && form.changed}
        <p role="status">
          Change the entries above as well: first add the new name servers there, and take an old one out here only when nobody remembers it any more,
          often after a day or two.
        </p>
      {/if}
    </fieldset>
  </form>
{/if}

{#if editable && able.length}
  <Foot
    form="{uid}-form"
    fresh={!zone}
    changed={form.changed}
    busy={form.busy}
    problem={refused ? form.besides("name_servers") : form.problem}
    undo={() => (form.undo(), (tried = false), (half = ""))}
    {remove}
    cancel={() => (form.undo(), close())}
  />
{/if}

<style>
  fieldset {
    margin: 0;
    gap: 1.1rem;
  }
  form {
    padding-bottom: 1rem;
  }
  .none {
    margin-top: 1rem;
  }
  .hosts,
  .host {
    display: grid;
    gap: 0.5rem;
  }
  .host {
    padding: 0.6rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: 4px;
  }
</style>
