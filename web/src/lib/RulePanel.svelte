<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one rule, as it is or a new one. Made anew for every selection, like Panel.svelte. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type Selection, type Side } from "./api";
  import { draftOf, needless, serviceOf, title, waiting } from "./rules";
  import ServicePick from "./ServicePick.svelte";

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
  const start = untrack(() => cloud.rules.find((rule) => rule.id === id));
  const editable = $derived(cloud.me.role !== "viewer");
  const text = (side?: Side) => (side ? `${side.kind} ${side.id}` : "");
  const side = (text: string) => {
    const [kind, id] = text.split(" ") as [Side["kind"], string];
    return { kind, id };
  };

  let from = $state(text(start?.from ?? untrack(() => selection.from)));
  let to = $state(text(start?.to ?? untrack(() => selection.to)));
  let drafts = $state(start?.services.map(draftOf) ?? [{ what: "SSH", ports: "" }]);
  let note = $state(start?.note ?? "");
  let problem = $state("");
  let busy = $state(false);

  const sides = $derived(from && to ? { from: side(from), to: side(to) } : undefined);
  const open = $derived(sides && needless(cloud, sides.from, sides.to));
  const late = $derived(waiting(cloud));
  // Between networks, a network means the machines that have it as their first.
  const across = $derived(sides && from !== to && [sides.from, sides.to].some((side) => side.kind === "network"));

  async function attempt(action: () => Promise<{ data?: unknown; error?: { error: string }; response: Response }>) {
    busy = true;
    problem = "";
    try {
      const { data, error, response } = await action();
      if (response.ok) return { data };
      problem = error?.error ?? `The server answered ${response.status}.`;
    } catch {
      problem = "The server cannot be reached.";
    } finally {
      busy = false;
    }
    return undefined;
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const services = drafts.map(serviceOf).filter((service) => !!service);
    if (!sides || services.length !== drafts.length) return;
    const body = { ...sides, services, note };
    const answer = await attempt(() =>
      id ? api.PUT("/api/v1/rules/{id}", { params: { path: { id } }, body }) : api.POST("/api/v1/rules", { body }),
    );
    if (answer) await done(id ? undefined : (answer.data as { id: string }).id);
  }

  async function remove() {
    const rule = cloud.rules.find((rule) => rule.id === id);
    if (!id || !rule || !confirm(`Remove the rule ${title(cloud, rule)}? What goes on because of it ends.`)) return;
    if (await attempt(() => api.DELETE("/api/v1/rules/{id}", { params: { path: { id } } }))) {
      close();
      await done();
    }
  }
</script>

{#snippet choices()}
  <option value="" disabled>choose …</option>
  <optgroup label="Machines">
    {#each cloud.vms as vm (vm.id)}<option value="vm {vm.id}">{vm.name}{vm.interfaces.length ? "" : " (in no network)"}</option>{/each}
  </optgroup>
  <optgroup label="All of a network">
    {#each cloud.networks as network (network.id)}<option value="network {network.id}">{network.name}</option>{/each}
  </optgroup>
{/snippet}

<header>
  <h2>{id ? "" : "New "}rule</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

<form onsubmit={save}>
  <fieldset disabled={!editable || busy}>
    <label>Who begins <select bind:value={from} required>{@render choices()}</select></label>
    <label>Who is reached <select bind:value={to} required>{@render choices()}</select></label>
    <div class="group" role="group" aria-label="With what">
      <span>With what</span>
      {#each drafts as _, at (at)}
        <div class="service">
          <ServicePick bind:draft={drafts[at]!} />
          {#if drafts.length > 1}
            <button type="button" class="plain" onclick={() => drafts.splice(at, 1)} aria-label="Remove this service">×</button>
          {/if}
        </div>
      {/each}
      {#if drafts.length < 32}
        <button type="button" onclick={() => drafts.push({ what: "tcp", ports: "" })}>Add a service</button>
      {/if}
    </div>
    <label>What for <input bind:value={note} maxlength="200" placeholder="the shop reads its orders" /></label>
    {#if open}
      <p class="hint">Not needed: {open.name} is open, all in it reach each other. The rule counts once it is closed.</p>
    {:else if across}
      <small>Towards another network, a network means the machines that have it as their first.</small>
    {/if}
    <small>Answers may come back by themselves. The machine's own firewall has to let it in as well.</small>
    {#if problem}<p class="error" role="alert">{problem}</p>{/if}
    {#if editable}
      <div class="actions">
        <button class="main" type="submit">{id ? "Save" : "Allow"}</button>
        {#if id}<button type="button" onclick={remove}>Remove</button>{/if}
      </div>
    {/if}
  </fieldset>
</form>
{#if id && late.length}<p class="late">Not confirmed yet by {late.join(", ")}.</p>{/if}

<style>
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
