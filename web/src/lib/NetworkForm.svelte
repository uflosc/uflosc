<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one network, as it is or a new one: what goes inside it and out of it, its rules and its machines. Made anew for
     every selection. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type Outside, type Selection } from "./api";
  import { Form, toWrong } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { misnamed } from "./machine";
  import { OUTSIDE, about, apart, elsewhere, services, title, wayOut } from "./rules";
  import Tabs from "./Tabs.svelte";
  import { match } from "./zones";

  let {
    cloud,
    id,
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    id: string | null;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  let tab = $state("settings");
  let tried = $state(false);
  const editable = $derived(cloud.me.role !== "viewer");
  const planned = $derived(cloud.networks.find((network) => network.id === id));
  const form = new Form(
    () => planned?.name ?? "the new network",
    () => planned && { name: planned.name, cidr: planned.cidr, closed: !!planned.closed, outside: planned.outside ?? "internet" },
    () => ({ name: "", cidr: "", closed: false, outside: "internet" as Outside }),
    save,
    () => cloud.revisions[id ?? ""],
  );
  const draft = $derived(form.draft);
  const unnamed = $derived(tried ? misnamed(draft.name.trim(), cloud.networks.filter((network) => network.id !== id), "network") : "");

  const members = $derived(id ? cloud.vms.filter((vm) => vm.interfaces.some((at) => at.network === id)) : []);
  const rules = $derived(id ? about(cloud, id) : []);
  // Who loses whom when it is closed; whose way out it is; and who does not ask it.
  const cut = $derived(id ? apart(cloud, id) : []);
  const leaving = $derived(cloud.vms.filter((vm) => id && wayOut(cloud, vm)?.id === id));
  const unasked = $derived(members.filter((vm) => elsewhere(cloud, vm)));
  const names = (vms: { name: string }[]) => vms.map(({ name }) => name).join(", ");

  async function save(): Promise<boolean> {
    tried = true;
    const body = { name: draft.name.trim(), cidr: draft.cidr.trim() || null, closed: draft.closed, outside: draft.outside };
    const params = { path: { id: id ?? "" }, header: match(form.revision) };
    const answer =
      !unnamed &&
      (await form.attempt(() => (id ? api.PUT("/api/v1/networks/{id}", { params, body }) : api.POST("/api/v1/networks", { body }))));
    if (!answer) {
      tab = "settings";
      await toWrong(element);
      return false;
    }
    form.settle();
    tried = false;
    await done(id ? undefined : answer.data?.id);
    return true;
  }

  async function remove() {
    if (!id || !confirm(`Remove the network ${planned?.name} from the plan?`)) return;
    const params = { path: { id }, header: match(form.revision) };
    if (!(await form.attempt(() => api.DELETE("/api/v1/networks/{id}", { params })))) return;
    close();
    await done();
  }

  const undo = () => (form.undo(), (tried = false));
  const first = (node: HTMLElement) => {
    if (untrack(() => !id)) node.querySelector("input")?.focus();
  };
</script>

<header>
  <h2 class:name={id}>{planned?.name ?? "New network"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if planned}
  <div class="sides">
    <Tabs
      id={uid}
      label="About {planned.name}"
      tabs={[["settings", "Settings"], ["rules", "Rules", rules.length], ["machines", "Machines", members.length]]}
      bind:value={tab}
    />
  </div>
{/if}

<div id="{uid}-settings" role={planned && "tabpanel"} aria-labelledby={planned && `${uid}-settings-tab`} hidden={tab !== "settings"}>
  <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
    <fieldset class:reading={!editable} disabled={!editable || form.busy}>
      <div {@attach first}>
        <Field label="Name" error={unnamed || form.at("name")}>
          {#snippet children(at)}
            <input {...at} bind:value={draft.name} maxlength="63" spellcheck="false" autocapitalize="off" placeholder="inside" />
          {/snippet}
        </Field>
      </div>
      <Field label="Addresses" error={form.at("cidr")} hint={id ? undefined : "Empty for the next free ones."}>
        {#snippet children(at)}
          <input {...at} bind:value={draft.cidr} maxlength="18" spellcheck="false" placeholder="10.10.0.0/24" />
        {/snippet}
      </Field>

      <div class="one" role="group" aria-labelledby="{uid}-inside">
        <strong id="{uid}-inside">Between its machines</strong>
        <div class="choice">
          <button type="button" aria-pressed={!draft.closed} onclick={() => (draft.closed = false)}>Everything</button>
          <button type="button" aria-pressed={draft.closed} onclick={() => (draft.closed = true)}>Only what rules allow</button>
        </div>
        <small>
          {#if draft.closed}
            Looking for others with mDNS, such as for printers, does not work in it.
          {:else if planned?.closed}
            Open again, everything goes between all of them, whatever the rules say.
          {:else}
            From other networks, a rule is always needed.
          {/if}
        </small>
        {#if draft.closed && planned && !planned.closed && cut.length}
          <p role="status"><strong>{names(cut)}</strong> then lose each other at once, but for what rules allow. What these allow goes on.</p>
        {/if}
      </div>

      <div class="one" role="group" aria-labelledby="{uid}-outside">
        <strong id="{uid}-outside">What they reach outside</strong>
        <div class="choice">
          {#each Object.entries(OUTSIDE) as [value, label] (value)}
            <button type="button" aria-pressed={draft.outside === value} onclick={() => (draft.outside = value as Outside)}>{label}</button>
          {/each}
        </div>
        <small>
          {#if draft.outside === "internet"}
            No private addresses: neither the network their host is in, such as the one at home, nor the host itself.
          {:else if draft.outside === "all"}
            Also the network their host is in, such as the one at home, with everything there.
          {:else}
            Neither the internet nor the network their host is in; names there are not looked up either.
          {/if}
          The first network of a machine counts.
        </small>
        {#if planned && planned.outside !== "nothing" && draft.outside !== "all" && draft.outside !== planned.outside && leaving.length}
          <p role="status">
            <strong>{names(leaving)}</strong> then {leaving.length > 1 ? "lose" : "loses"}
            {draft.outside === "nothing" ? "all that is outside" : "what is around the host"}; what goes on there ends.
          </p>
        {/if}
        {#if draft.outside !== "all" && unasked.length}
          <p role="status">
            Not for <strong>{names(unasked)}</strong>: outside of the cloud {unasked.length > 1 ? "they go" : "it goes"} through the computer
            {unasked.length > 1 ? "they run" : "it runs"} on.
          </p>
        {/if}
      </div>
    </fieldset>
  </form>
</div>

{#if id}
  <div id="{uid}-rules" role="tabpanel" aria-labelledby="{uid}-rules-tab" hidden={tab !== "rules"}>
    <div class="list">
      {#each rules as rule (rule.id)}
        <div>
          <button class="link" onclick={() => select({ kind: "rule", id: rule.id })}>{title(cloud, rule)}</button>
          <small>{services(rule)}{rule.note ? ` · ${rule.note}` : ""}</small>
        </div>
      {:else}
        <p>None for all here, and none between machines here.</p>
      {/each}
      {#if editable}
        <button onclick={() => select({ kind: "rule", id: null, from: { kind: "network", id }, to: { kind: "network", id } })}>
          Allow something among all here
        </button>
      {/if}
    </div>
  </div>
  <div id="{uid}-machines" role="tabpanel" aria-labelledby="{uid}-machines-tab" hidden={tab !== "machines"}>
    <div class="list">
      {#each members as vm (vm.id)}
        <div>
          <button class="link" onclick={() => select({ kind: "vm", id: vm.id })}>{vm.name}</button>
          <small>
            {vm.interfaces.find((at) => at.network === id)?.address}{vm.interfaces.length > 1 && vm.interfaces[0]?.network === id ? " · its way out" : ""}
          </small>
        </div>
      {:else}
        <p>None. A machine is put in a network at the machine.</p>
      {/each}
    </div>
  </div>
{/if}

{#if editable}
  <Foot
    form="{uid}-form"
    fresh={!id}
    changed={form.changed}
    busy={form.busy}
    problem={unnamed ? "" : form.besides("name", "cidr")}
    {undo}
    {remove}
    cancel={() => (undo(), close())}
  />
{/if}

<style>
  .sides {
    margin: 0.8rem -1rem 0;
    padding: 0 1rem;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* Its name, as it was given. */
  h2.name::first-letter {
    text-transform: none;
  }
  form {
    padding-bottom: 1rem;
  }
  fieldset {
    gap: 1.1rem;
  }
  .one {
    display: grid;
    gap: 0.45rem;
    justify-items: start;
  }
  .one > strong {
    font-weight: 500;
  }
  .list {
    display: grid;
    gap: 0.8rem;
    justify-items: start;
    margin: 1rem 0;
  }
  .list > div {
    display: grid;
    justify-items: start;
    overflow-wrap: anywhere;
  }
</style>
