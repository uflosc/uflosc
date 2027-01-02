<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one machine, as it is or a new one: what is always needed first, the rest folded up with what is in it.
     It is made anew for every selection. -->
<script lang="ts">
  import { untrack } from "svelte";
  import Access from "./Access.svelte";
  import { ARCHS, SYSTEMS, agentOn, api, guestOf, type Cloud, type Selection } from "./api";
  import { Form, toWrong } from "./drafts.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import Invite from "./Invite.svelte";
  import { check, draftOf, exits, fresh, keysIn, wanted } from "./machine";
  import { sentence } from "./messages";
  import More from "./More.svelte";
  import Power from "./Power.svelte";
  import State from "./State.svelte";
  import Tabs from "./Tabs.svelte";
  import { addressesOf, match } from "./zones";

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
  // Errors show once somebody tried to save, not while the first letter is typed.
  let tried = $state(false);

  const editable = $derived(cloud.me.role !== "viewer");
  const planned = $derived(id ? cloud.vms.find((vm) => vm.id === id) : undefined);
  const form = new Form(
    () => planned?.name ?? "the new machine",
    () => planned && draftOf(planned),
    () => fresh(cloud),
    save,
    () => cloud.revisions[id ?? ""],
  );
  const draft = $derived(form.draft);
  const errors = $derived(tried ? check(draft, cloud, id) : {});
  const wrong = (start: string) => Object.keys(errors).some((field) => field.startsWith(start));

  // Once its host may have made it, a machine stays what it is and where it is.
  const fixed = $derived(!!planned?.power);
  const host = $derived(cloud.hosts.find((host) => host.id === draft.host));
  const makers = $derived(cloud.hosts.filter((host) => host.driver !== "gateway" || host.id === draft.host));
  const recipes = $derived(agentOn(cloud, draft.host)?.facts?.recipes ?? []);
  // Nobody asks its networks when it leaves the cloud through a computer that is not uflosc's.
  const asked = $derived(!host || host.driver === "hypervisor");
  const guest = $derived(id ? guestOf(cloud, id) : undefined);

  // Who can take requests from outside.
  const gates = $derived(cloud.hosts.filter((host) => host.link?.endpoint));
  const ways = $derived(exits(cloud, draft, id));
  const leaving = $derived(cloud.leaving.find(({ vm }) => vm === id));
  const gateName = (id: string) => cloud.hosts.find((host) => host.id === id)?.name ?? "?";
  const entry = (id: string) => {
    const gate = gates.find((gate) => gate.id === id);
    return addressesOf(cloud, gate).join(" and ");
  };
  // Whether a host of the cloud answers for the name in DNS.
  const zoned = (name: string) => cloud.hosts.some((host) => host.zones.some((zone) => name === zone || name.endsWith(`.${zone}`)));
  const trouble = (way: { name: string; host: string }) =>
    agentOn(cloud, way.host)?.facts?.ways.find((found) => found.name === way.name)?.problem;
  const shut = (port: { outside: number | null; host: string }) =>
    agentOn(cloud, port.host)?.facts?.ports.find((found) => found.port === port.outside)?.problem;
  // The next number nobody has at that host, from one everybody may have.
  const unused = (host: string) => {
    const taken = [...cloud.vms.filter((other) => other.id !== id).flatMap((other) => other.ports), ...draft.ports];
    let port = 2222;
    while (taken.some((other) => other.host === host && other.outside === port)) port += 1;
    return port;
  };

  const count = (all: unknown[], one: string) => (all.length ? `${all.length} ${one}${all.length > 1 ? "s" : ""}` : "none");

  /** A host decides what its machines are made of. */
  function placed() {
    // Where it is now it may leave by itself, or only through another one.
    if (!exits(cloud, draft, id).some((host) => host.id === draft.leaves)) draft.leaves = "";
    if (!host || fixed) return;
    draft.arch = host.arch;
    if (host.system !== "macos") draft.system = "nixos";
  }

  function chosen() {
    const recipe = recipes.find((recipe) => recipe.id === draft.recipe);
    if (recipe && !fixed) draft.system = recipe.system === "macos" ? "macos" : "nixos";
  }

  const toggle = (network: string) =>
    (draft.networks = draft.networks.includes(network) ? draft.networks.filter((id) => id !== network) : [...draft.networks, network]);

  async function save(): Promise<boolean> {
    tried = true;
    if (Object.keys(check(draft, cloud, id)).length) {
      tab = "settings";
      await toWrong(element);
      return false;
    }
    const body = wanted(draft);
    const answer = await form.attempt(() =>
      id ? api.PUT("/api/v1/vms/{id}", { params: { path: { id }, header: match(form.revision) }, body }) : api.POST("/api/v1/vms", { body }),
    );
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

  function undo() {
    form.undo();
    tried = false;
  }

  async function remove() {
    const kept = planned?.power ? " Its host stops it; the virtual machine and its data stay there." : "";
    if (!id || !confirm(`Remove ${planned?.name ?? "this machine"} from the plan?${kept}`)) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/vms/{id}", { params: { path: { id }, header: match(form.revision) } })))) return;
    close();
    await done();
  }

  const first = (node: HTMLElement) => {
    if (untrack(() => !id)) node.querySelector("input")?.focus();
  };
</script>

<header>
  <h2 class:name={id}>{id ? (planned?.name ?? draft.name) : "New machine"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if planned}
  <Power {cloud} vm={planned} {editable} {done} />
  <div class="sides">
    <Tabs
      id={uid}
      label="About {planned.name}"
      tabs={[
        ["settings", "Settings"],
        ["access", "Who gets in"],
        ["agent", "Agent"],
      ]}
      bind:value={tab}
    />
  </div>
{/if}

<div id="{uid}-settings" class="tab" role={planned && "tabpanel"} aria-labelledby={planned && `${uid}-settings-tab`} hidden={tab !== "settings"}>
  <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
    <fieldset class:reading={!editable} disabled={!editable || form.busy}>
      <div {@attach first}>
        <Field label="Name" error={errors.name} hint={id ? undefined : "Others in its networks reach it by this name."}>
          {#snippet children(at)}
            <input {...at} bind:value={draft.name} maxlength="63" spellcheck="false" autocapitalize="off" placeholder="web" />
          {/snippet}
        </Field>
      </div>
      <Field
        label="Host"
        error={errors.host}
        hint={fixed ? "It stays where it was made." : draft.host ? undefined : "It can be planned without one and placed later."}
      >
        {#snippet children(at)}
          <select {...at} bind:value={draft.host} disabled={fixed} onchange={placed}>
            <option value="">not placed</option>
            {#each makers as maker (maker.id)}<option value={maker.id}>{maker.name}</option>{/each}
          </select>
        {/snippet}
      </Field>
      <Field label="Made from" hint={fixed ? undefined : "A recipe of omaflake or an image of the hypervisor. Needed to start it from here."}>
        {#snippet children(at)}
          <input
            {...at}
            bind:value={draft.recipe}
            disabled={fixed}
            onchange={chosen}
            list="{uid}-recipes"
            maxlength="200"
            spellcheck="false"
            autocapitalize="off"
            placeholder="omaflake.nixos.neovim-minimal"
          />
          <datalist id="{uid}-recipes">
            {#each recipes as recipe (recipe.id)}
              <option value={recipe.id}>{recipe.built ? "" : "its image is built at the first start"}</option>
            {/each}
          </datalist>
        {/snippet}
      </Field>
    </fieldset>

    <fieldset class="part" disabled={!editable || form.busy}>
      <legend>Size</legend>
      <div class="size">
        <Field label="CPUs" error={errors.cpus}>
          {#snippet children(at)}<input {...at} type="number" bind:value={draft.cpus} min="1" max="256" />{/snippet}
        </Field>
        <Field label="Memory, GiB" error={errors.memory}>
          {#snippet children(at)}<input {...at} type="number" bind:value={draft.memory} min="0.5" step="0.5" />{/snippet}
        </Field>
        <Field label="Disk, GiB" error={errors.disk}>
          {#snippet children(at)}<input {...at} type="number" bind:value={draft.disk} min="1" />{/snippet}
        </Field>
      </div>
    </fieldset>

    <fieldset class="part" disabled={!editable || form.busy}>
      <legend>Networks</legend>
      <div class="networks">
        {#each cloud.networks as other (other.id)}
          {@const address = planned?.interfaces.find((at) => at.network === other.id)?.address}
          {@const inside = draft.networks.includes(other.id)}
          <div>
            <label class="check">
              <input type="checkbox" checked={inside} onchange={() => toggle(other.id)} />
              <span>{other.name} <small>{inside ? (address ?? "gets an address") : other.cidr}{other.closed ? " · closed" : ""}</small></span>
            </label>
            {#if inside && asked && draft.networks.length > 1}
              {#if draft.networks[0] === other.id}
                <small>the way out</small>
              {:else}
                <button
                  type="button"
                  class="link"
                  onclick={() => (draft.networks = [other.id, ...draft.networks.filter((id) => id !== other.id)])}
                  aria-label="Make {other.name} the way out">make it the way out</button
                >
              {/if}
            {/if}
          </div>
        {:else}
          <small>There is no network yet.</small>
        {/each}
      </div>
      <small>
        {#if !draft.networks.length}
          Without a network it reaches the outside, and no other machine.
        {:else if asked && draft.networks.length > 1}
          It leaves the cloud through the way out, and that network says what it reaches there.
        {/if}
        {#if fixed && asked}A change counts from the next time it is started here.{/if}
      </small>
    </fieldset>

    <fieldset class="parts" class:reading={!editable} disabled={!editable || form.busy}>
      <More title="Web addresses" says={draft.ways.map((way) => way.name || "…").join(", ") || "none"} wrong={wrong("way")}>
        {#each draft.ways as way, at (at)}
          <div class="entry">
            <div class="line">
              <Field label="Address {draft.ways.length > 1 ? at + 1 : ''}" error={errors[`way ${at} name`]}>
                {#snippet children(field)}
                  <input {...field} bind:value={way.name} maxlength="253" spellcheck="false" autocapitalize="off" placeholder="www.example.org" />
                {/snippet}
              </Field>
              <button type="button" class="plain" onclick={() => draft.ways.splice(at, 1)} aria-label="Remove {way.name || 'this address'}">×</button>
            </div>
            <div class="two">
              <Field label="Port in the machine" error={errors[`way ${at} port`]}>
                {#snippet children(field)}<input {...field} type="number" bind:value={way.port} min="1" max="65535" />{/snippet}
              </Field>
              {#if gates.length > 1 || !gates.some((gate) => gate.id === way.host)}
                <Field label="Through">
                  {#snippet children(field)}
                    <select {...field} bind:value={way.host}>
                      {#each gates as gate (gate.id)}<option value={gate.id}>{gate.name}</option>{/each}
                    </select>
                  {/snippet}
                </Field>
              {/if}
            </div>
            {#if trouble(way)}<p class="error">No certificate: {trouble(way)}</p>{/if}
            {#if way.name && !zoned(way.name.trim())}<small>Its DNS entry has to lead to {entry(way.host)}.</small>{/if}
          </div>
        {/each}
        {#if gates.length}
          <button type="button" onclick={() => draft.ways.push({ name: "", port: 80, host: gates[0]!.id })}>Add a web address</button>
          <small>
            Everybody on the internet reaches the machine there with HTTPS. The certificate is made by itself and makes the name public.
          </small>
        {:else}
          <small>To reach it from outside, a host everybody reaches is needed first, such as a gateway.</small>
        {/if}
      </More>

      <More
        title="Ports from outside"
        says={draft.ports.map((port) => `${port.outside ?? "…"} → ${port.inside ?? "…"}`).join(", ") || "none"}
        wrong={wrong("port")}
      >
        {#each draft.ports as port, at (at)}
          <div class="entry">
            <div class="line">
              <Field label="Port outside" error={errors[`port ${at} outside`]}>
                {#snippet children(field)}<input {...field} type="number" bind:value={port.outside} min="1" max="65535" />{/snippet}
              </Field>
              <Field label="In the machine" error={errors[`port ${at} inside`]}>
                {#snippet children(field)}<input {...field} type="number" bind:value={port.inside} min="1" max="65535" />{/snippet}
              </Field>
              <button type="button" class="plain" onclick={() => draft.ports.splice(at, 1)} aria-label="Remove port {port.outside}">×</button>
            </div>
            {#if gates.length > 1 || !gates.some((gate) => gate.id === port.host)}
              <Field label="Of">
                {#snippet children(field)}
                  <select {...field} bind:value={port.host}>
                    {#each gates as gate (gate.id)}<option value={gate.id}>{gate.name}</option>{/each}
                  </select>
                {/snippet}
              </Field>
            {/if}
            {#if shut(port)}<p class="error">Closed: {shut(port)}</p>{/if}
            <small>Reached at {entry(port.host) || gateName(port.host)}, port {port.outside ?? "…"}.</small>
            <label class="check">
              <input type="checkbox" bind:checked={port.proxy} />
              <span>Tell the machine who connects <small>PROXY protocol; it has to expect that</small></span>
            </label>
          </div>
        {/each}
        {#if gates.length}
          <button type="button" onclick={() => draft.ports.push({ host: gates[0]!.id, outside: unused(gates[0]!.id), inside: 22, proxy: false })}>Add a port</button>
          <small>For what is not a web page, such as Git over SSH: everybody on the internet reaches the machine there, over TCP.</small>
        {:else}
          <small>To reach it from outside, a host everybody reaches is needed first, such as a gateway.</small>
        {/if}
      </More>

      {#if draft.leaves || (draft.networks.length && ways.length)}
        <More
          title="Way to the internet"
          says={draft.leaves ? `through ${gateName(draft.leaves)}` : "through its own host"}
          open={!!leaving?.problem}
          wrong={!!form.at("leaves_through")}
        >
          <Field
            label="Leaves through"
            error={form.at("leaves_through")}
            hint={draft.leaves
              ? `Others see the address of ${gateName(draft.leaves)}. While that host is away, nothing gets out.`
              : "Others see the address of its own host. A mail server at home needs another one, whose address stays."}
          >
            {#snippet children(at)}
              <select {...at} bind:value={draft.leaves}>
                <option value="">{host?.name ?? "its own host"}</option>
                {#each ways as way (way.id)}<option value={way.id}>{way.name}</option>{/each}
              </select>
            {/snippet}
          </Field>
          {#if leaving?.problem && leaving.through === draft.leaves}<p class="error">{sentence(leaving.problem)}</p>{/if}
        </More>
      {/if}

      <More title="SSH keys" says={count(keysIn(draft), "key")} wrong={wrong("keys")}>
        <Field label="Public keys, one per line" error={errors.keys} hint="Who has the private one signs in to the machine.">
          {#snippet children(at)}
            <textarea {...at} bind:value={draft.keys} rows="4" spellcheck="false" autocapitalize="off" placeholder="ssh-ed25519 …"></textarea>
          {/snippet}
        </Field>
      </More>

      <More title="System" says="{SYSTEMS[draft.system]} on {draft.arch}">
        <div class="two">
          <Field label="System">
            {#snippet children(at)}
              <select {...at} bind:value={draft.system} disabled={fixed} onchange={() => draft.system === "macos" && (draft.arch = "aarch64")}>
                {#each Object.entries(SYSTEMS) as [value, label] (value)}<option {value}>{label}</option>{/each}
              </select>
            {/snippet}
          </Field>
          <Field label="Architecture">
            {#snippet children(at)}
              <select {...at} bind:value={draft.arch} disabled={fixed || draft.system === "macos"}>
                {#each ARCHS as arch (arch)}<option value={arch}>{arch}</option>{/each}
              </select>
            {/snippet}
          </Field>
        </div>
        <small>{fixed ? "It stays what it was made as." : "Its host sets this by itself when it is placed."}</small>
      </More>
    </fieldset>
  </form>
</div>

{#if planned}
  <div id="{uid}-access" class="tab" role="tabpanel" aria-labelledby="{uid}-access-tab" hidden={tab !== "access"}>
    {#if tab === "access"}<Access {cloud} vm={planned} {done} {select} />{/if}
  </div>
  <div id="{uid}-agent" class="tab" role="tabpanel" aria-labelledby="{uid}-agent-tab" hidden={tab !== "agent"}>
    <section>
      {#if guest}
        <dl>
          <dt>State</dt>
          <dd>
            <State
              state={guest.problem ? "problem" : guest.online ? "online" : "offline"}
              says="{guest.online ? 'online' : 'offline'}{guest.online && !guest.settled && !guest.problem ? ', settings on their way' : ''}"
            />
          </dd>
          {#if guest.facts}
            <dt>System</dt>
            <dd>{guest.facts.system} · {guest.facts.arch}</dd>
            <dt>Address</dt>
            <dd>{guest.facts.address ?? "unknown"}</dd>
            {#if guest.facts.host}
              <dt>Runs on</dt>
              <dd>{guest.facts.host}</dd>
            {/if}
          {/if}
        </dl>
        {#if guest.problem}<p class="error">{guest.problem}</p>{/if}
      {:else}
        <p>Nothing has joined as this machine yet. Its agent reports how it is and keeps its SSH keys as they are here.</p>
      {/if}
      {#if cloud.me.role === "admin"}<Invite vm={id} available={cloud.agents} again={!!guest} />{/if}
    </section>
  </div>
{/if}

{#if editable}
  <Foot
    form="{uid}-form"
    fresh={!id}
    changed={form.changed}
    busy={form.busy}
    problem={form.besides("leaves_through")}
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
  /* Its name, as it was given. */
  h2.name::first-letter {
    text-transform: none;
  }
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .tab > :global(section:first-child) {
    margin-top: 1rem;
    padding-top: 0;
    border-top: 0;
  }
  .part {
    gap: 0.5rem;
    margin-top: 1.1rem;
    padding-top: 0.9rem;
    border-top: 1px solid var(--border);
  }
  /* A legend does not take part in the grid, and sits on the border unless it floats. */
  .part > legend {
    float: left;
    width: 100%;
    padding: 0;
  }
  .parts {
    gap: 0;
    margin-top: 1.1rem;
    padding-bottom: 1rem;
  }
  .size {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0.6rem;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(8rem, 1fr));
    gap: 0.6rem;
  }
  .networks {
    display: grid;
    gap: 0.4rem;
  }
  .networks > div {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
    justify-content: space-between;
  }
  .networks button {
    font-size: 0.8rem;
  }
  .entry {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.6rem;
    padding: 0.7rem;
    border: 1px solid var(--border);
    border-radius: 4px;
  }
  .line {
    display: flex;
    gap: 0.5rem;
  }
  .line > :global(.field) {
    flex: 1;
  }
  .line > button {
    align-self: start;
    margin-top: 1.5rem;
  }
  .parts :global(details > div > button) {
    justify-self: start;
  }
</style>
