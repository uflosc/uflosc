<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one network or host – as it is, or a new one. It is made anew for every selection. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, when, type Cloud, type NewHost, type Outside, type Selection } from "./api";
  import { Form, type Answer as Said } from "./drafts.svelte";
  import Fact from "./Fact.svelte";
  import Foot from "./Foot.svelte";
  import HostAgent from "./HostAgent.svelte";
  import { sentence } from "./messages";
  import { OUTSIDE, about, apart, elsewhere, services, wayOut, title as ruleTitle } from "./rules";
  import { match } from "./zones";

  let {
    cloud,
    kind,
    id,
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    kind: "network" | "host";
    id: string | null;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  const title = { network: "network", host: "host" };
  const role = untrack(() => cloud.me.role);
  const editable = untrack(() => role === "admin" || (role === "operator" && kind !== "host"));

  const the = {
    network: () => cloud.networks.find((network) => network.id === id),
    host: () => cloud.hosts.find((host) => host.id === id),
  };

  // What is there, or what something new starts with, as it is typed.
  function drafts() {
    const [net, computer] = [the.network(), the.host()];
    return {
      network: {
        name: net?.name ?? "",
        cidr: net?.cidr ?? "",
        open: !net?.closed,
        outside: net?.outside ?? ("internet" as Outside),
      },
      host: {
        name: computer?.name ?? "",
        system: computer?.system ?? "linux",
        arch: computer?.arch ?? "x86_64",
        driver: computer?.driver ?? "omaflake",
        endpoint: computer?.link?.endpoint ?? "",
        ipv6: computer?.ipv6 ?? "",
        link_key: computer?.link?.key ?? "",
        changing: !!computer?.changing,
        address_service: computer?.changing?.asks ?? "",
      } as NewHost,
    };
  }

  const formId = $props.id();
  let element = $state<HTMLFormElement>();
  const form = new Form(
    () => the[kind]()?.name ?? `the new ${title[kind]}`,
    () => (the[kind]() ? drafts() : undefined),
    drafts,
    save,
  );
  const network = $derived(form.draft.network);
  const host = $derived(form.draft.host);

  const closed = $derived(!!cloud.networks.find((network) => network.id === id)?.closed);
  // Who loses whom when this network is closed, and the rules about it.
  const cut = $derived(id && kind === "network" ? apart(cloud, id) : []);
  // What this network lets out now, whose way out it is, and who does not ask it.
  const outside = $derived(cloud.networks.find((network) => network.id === id)?.outside);
  const leaving = $derived(id && kind === "network" ? cloud.vms.filter((vm) => wayOut(cloud, vm)?.id === id) : []);
  const unasked = $derived(
    id && kind === "network"
      ? cloud.vms.filter((vm) => elsewhere(cloud, vm) && vm.interfaces.some((at) => at.network === id))
      : [],
  );
  const now = $derived(kind === "host" ? cloud.changing.find((one) => one.host === id) : undefined);
  const FOUND = { card: "Its own network card says so", host: "Another host hears it from there", service: "The service says so" };
  const fetches = $derived(kind === "host" ? cloud.copies.filter(({ hosts }) => hosts.some(({ host }) => host === id)) : []);
  const names = (vms: { name: string }[]) => vms.map(({ name }) => name).join(", ");
  const named = $derived(id && kind === "network" ? about(cloud, id) : []);

  type Answer = Said & { data?: { id: string } | undefined };

  function ask(): Promise<Answer> {
    const params = { path: { id: id ?? "" } };
    if (kind === "network") {
      const body = { name: network.name, cidr: network.cidr || null, closed: !network.open, outside: network.outside };
      return id ? api.PUT("/api/v1/networks/{id}", { params, body }) : api.POST("/api/v1/networks", { body });
    }
    // Its zones are written on the page Domains. They stay as they are, whatever became of them since.
    const zones = the.host()?.zones ?? [];
    const body = { ...host, ipv6: host.endpoint ? host.ipv6 : null, changing: !!host.endpoint && !!host.changing, zones };
    const header = match(cloud.revisions[id ?? ""]);
    return id ? api.PUT("/api/v1/hosts/{id}", { params: { ...params, header }, body }) : api.POST("/api/v1/hosts", { body });
  }

  async function save(): Promise<boolean> {
    if (!element?.reportValidity()) return false;
    const answer = await form.attempt(ask);
    if (!answer) return false;
    form.settle();
    await done(id ? undefined : answer.data?.id);
    return true;
  }

  async function remove() {
    if (!id || !confirm(`Remove this ${title[kind]} from the plan?`)) return;
    const params = { path: { id } };
    const action = (): Promise<Answer> => {
      if (kind === "network") return api.DELETE("/api/v1/networks/{id}", { params });
      return api.DELETE("/api/v1/hosts/{id}", { params });
    };
    if (!(await form.attempt(action))) return;
    close();
    await done();
  }
</script>

<header>
  <h2>{id ? "" : "New "}{title[kind]}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

<form id={formId} bind:this={element} onsubmit={(event) => (event.preventDefault(), save())}>
  <fieldset disabled={!editable || form.busy}>
    {#if kind === "network"}
      <label>Name <input bind:value={network.name} required maxlength="63" placeholder="inside" /></label>
      <label>
        Addresses
        <input bind:value={network.cidr} required={!!id} placeholder={id ? "" : "the next free ones"} />
      </label>
      <div class="group">
        <label class="check"><input type="checkbox" bind:checked={network.open} /> All machines here reach each other</label>
        <small>
          {#if !network.open}
            Closed: only what a rule allows goes. Looking for others with mDNS, such as for printers, does not work in it.
          {:else if closed}
            Open again, everything goes between all of them, whatever the rules say.
          {:else}
            Without this, only what a rule allows goes. From other networks, a rule is always needed.
          {/if}
        </small>
        {#if !network.open && !closed && cut.length}
          <p role="status">
            <strong>{names(cut)}</strong> then lose each other at once, but for what the rules below allow. What
            these allow goes on.
          </p>
        {/if}
      </div>
      <label>
        Its machines reach outside
        <select bind:value={network.outside}>
          {#each Object.entries(OUTSIDE) as [value, label] (value)}<option {value}>{label}</option>{/each}
        </select>
        <small>
          {#if network.outside === "internet"}
            No private addresses: neither the network their host is in, such as the one at home, nor the host itself.
          {:else if network.outside === "all"}
            Also the network their host is in, such as the one at home, with everything there.
          {:else}
            Neither the internet nor the network their host is in; names there are not looked up either.
          {/if}
          The first network of a machine counts.
        </small>
      </label>
      {#if outside && outside !== "nothing" && network.outside !== "all" && network.outside !== outside && leaving.length}
        <p role="status">
          <strong>{names(leaving)}</strong> then {leaving.length > 1 ? "lose" : "loses"}
          {network.outside === "nothing" ? "all that is outside" : "what is around the host"}; what goes on there ends.
        </p>
      {/if}
      {#if network.outside !== "all" && unasked.length}
        <p role="status">
          Not for <strong>{names(unasked)}</strong>: outside of the cloud {unasked.length > 1 ? "they go" : "it goes"} through the
          computer {unasked.length > 1 ? "they run" : "it runs"} on.
        </p>
      {/if}
    {:else}
      <label>Name <input bind:value={host.name} required maxlength="63" placeholder="mac-mini" /></label>
      <div class="pair">
        <label>
          System
          <select bind:value={host.system} onchange={() => host.system === "macos" && (host.arch = "aarch64")}>
            <option value="linux">Linux</option>
            <option value="macos">macOS</option>
          </select>
        </label>
        <label>
          Architecture
          <select bind:value={host.arch} disabled={host.system === "macos"}>
            <option value="x86_64">x86_64</option>
            <option value="aarch64">aarch64</option>
            <option value="riscv64">riscv64</option>
          </select>
        </label>
      </div>
      <label>
        Runs machines with
        <select bind:value={host.driver}>
          <option value="omaflake">omaflake</option>
          <option value="hypervisor">uflosc as the hypervisor</option>
          <option value="gateway">nothing: a gateway between hosts</option>
        </select>
      </label>
      {#if host.driver !== "omaflake"}
        <label>
          Reached from everywhere at
          <input bind:value={host.endpoint} maxlength="260" spellcheck="false" placeholder="203.0.113.7:51820" />
          <small>
            {host.driver === "gateway" ? "A gateway needs this." : "Empty for a host behind a router: it needs a gateway to reach others like it."}
          </small>
        </label>
        <label>
          Public key of its link
          <input bind:value={host.link_key} maxlength="44" spellcheck="false" placeholder="what uflosc-host key shows there" />
          <small>
            Needed before the invite if the host cannot reach this management layer directly. Others say it when they join.
          </small>
        </label>
        {#if host.endpoint}
          <label>
            Its address of IPv6, if it has one
            <input bind:value={host.ipv6} maxlength="45" spellcheck="false" autocapitalize="off" placeholder="2a01:db8::7" />
            <small>For web addresses and DNS. Everybody has to reach it there: many ask this one first.</small>
          </label>
          <label class="check">
            <input type="checkbox" bind:checked={host.changing} />
            <span>
              Its address changes by itself
              <small>As most at home do. What is above is where it is at first; uflosc follows it from there.</small>
            </span>
          </label>
          {#if now && host.changing}
            <Fact state={now.problem ? "problem" : now.by ? "online" : "planned"} title={`Now at ${[now.ipv4, now.ipv6].filter(Boolean).join(" and ") || "an unknown address"}`}>
              {#if now.problem}<p class="error">{sentence(now.problem)}</p>{/if}
              {#if now.by}<small>{FOUND[now.by]}{now.changed_ms ? `, since ${when(now.changed_ms)}` : ""}.</small>{/if}
            </Fact>
          {/if}
          {#if host.changing}
            <label>
              Service that tells it its address
              <input bind:value={host.address_service} maxlength="255" spellcheck="false" autocapitalize="off" placeholder="none" />
              <small>
                Only for a host behind a router that no other host hears from outside: an address with https:// that answers with the address of who
                asks. Whoever runs it learns yours.
              </small>
            </label>
          {/if}
        {/if}
        {#if the.host()?.link}<p><small>Its address among the hosts: {the.host()?.link?.address}</small></p>{/if}
      {/if}
    {/if}
  </fieldset>
</form>

{#if kind === "network" && id}
  <section>
    <h3>Rules</h3>
    {#each named as rule (rule.id)}
      <div class="rule">
        <button class="link" onclick={() => select({ kind: "rule", id: rule.id })}>{ruleTitle(cloud, rule)}</button>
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
  </section>
{/if}

{#if kind === "host" && id}
  {#if the.host()?.link?.endpoint}
    <section>
      <h3>Zones</h3>
      {#each the.host()?.zones ?? [] as zone (zone)}
        <button class="link" onclick={() => select({ kind: "zone", id: zone })}>{zone}</button>
      {/each}
      {#each fetches as { zone } (zone)}
        <span><button class="link" onclick={() => select({ kind: "zone", id: zone })}>{zone}</button> <small>managed elsewhere</small></span>
      {/each}
      {#if !the.host()?.zones.length && !fetches.length}
        <p>It answers for no domain. <a href="#domains">Add a zone</a> under Domains.</p>
      {/if}
    </section>
  {/if}
  <HostAgent {cloud} host={id} {done} />
{/if}

{#if editable}
  <Foot
    form={formId}
    fresh={!id}
    changed={form.changed}
    busy={form.busy}
    problem={form.problem}
    undo={() => form.undo()}
    {remove}
    cancel={() => (form.undo(), close())}
  />
{/if}

<style>
  .pair {
    display: flex;
    gap: 0.75rem;
  }
  .pair label {
    flex: 1;
    min-width: 0;
  }
  .rule {
    display: grid;
    overflow-wrap: anywhere;
  }
  .group {
    display: grid;
    gap: 0.35rem;
  }
</style>
