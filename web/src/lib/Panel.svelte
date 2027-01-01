<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one network, machine or host – as it is, or a new one. It is made anew for every selection. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { agentOn, api, guestOf, runs, type Cloud, type Kind, type NewHost, type NewVm, type Outside, type Selection } from "./api";
  import { Form, type Answer as Said } from "./drafts.svelte";
  import Access from "./Access.svelte";
  import Foot from "./Foot.svelte";
  import HostAgent from "./HostAgent.svelte";
  import Invite from "./Invite.svelte";
  import Power from "./Power.svelte";
  import Records from "./Records.svelte";
  import { OUTSIDE, about, apart, elsewhere, services, wayOut, title as ruleTitle } from "./rules";

  let {
    cloud,
    kind,
    id,
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    kind: Exclude<Kind, "rule">;
    id: string | null;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  const title = { network: "network", vm: "machine", host: "host" };
  const role = untrack(() => cloud.me.role);
  const editable = untrack(() => role === "admin" || (role === "operator" && kind !== "host"));

  const the = {
    network: () => cloud.networks.find((network) => network.id === id),
    vm: () => cloud.vms.find((vm) => vm.id === id),
    host: () => cloud.hosts.find((host) => host.id === id),
  };

  // What is there, or what something new starts with, as it is typed.
  function drafts() {
    const [net, machine, computer] = [the.network(), the.vm(), the.host()];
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
      } as NewHost,
      zones: computer?.zones.join("\n") ?? "",
      // What the host is called as the name server of each zone; empty: the usual name.
      called: Object.fromEntries(
        (computer?.zones ?? []).map((zone) => [zone, computer?.name_servers?.[zone]?.join(" ") ?? ""]),
      ) as Record<string, string>,
      vm: {
        name: machine?.name ?? "",
        system: machine?.system ?? ("nixos" as const),
        arch: machine?.arch ?? ("x86_64" as const),
        cpus: machine?.cpus ?? 2,
        memory: (machine?.memory_mib ?? 2048) / 1024,
        disk: machine?.disk_gib ?? 20,
        host: machine?.host ?? "",
        networks: machine?.interfaces.map((i) => i.network) ?? cloud.networks.slice(0, 1).map((n) => n.id),
        keys: machine?.ssh_keys.join("\n") ?? "",
        recipe: machine?.recipe ?? "",
        ways: (machine?.ways ?? []).map((way) => ({ ...way })),
        ports: (machine?.ports ?? []).map((port) => ({ ...port, proxy: port.proxy ?? false })),
      },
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
  const vm = $derived(form.draft.vm);
  const called = $derived(form.draft.called);
  const listed = $derived([...new Set(form.draft.zones.split("\n").map((zone) => zone.trim().replace(/\.$/, "").toLowerCase()).filter(Boolean))]);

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
  const names = (vms: { name: string }[]) => vms.map(({ name }) => name).join(", ");
  const named = $derived(id && kind === "network" ? about(cloud, id) : []);

  const planned = $derived(id && kind === "vm" ? cloud.vms.find((vm) => vm.id === id) : undefined);
  // Once its host may have made it, a machine stays what it is and where it is.
  const fixed = $derived(!!planned?.power);
  const recipes = $derived((agentOn(cloud, vm.host)?.facts?.recipes ?? []).filter((recipe) => recipe.system === vm.system));
  const onHypervisor = $derived(cloud.hosts.find((host) => host.id === vm.host)?.driver === "hypervisor");
  // Who can take requests from outside.
  const gates = $derived(cloud.hosts.filter((host) => host.link?.endpoint));
  const entry = (id: string) => {
    const gate = gates.find((gate) => gate.id === id);
    return [gate?.link?.endpoint?.replace(/:\d+$/, ""), gate?.ipv6].filter(Boolean).join(" and ");
  };
  // The name it has in the zone without one being chosen, if that is known.
  const usual = (zone: string) => {
    if (the.host()?.name_servers?.[zone]) return "the usual name";
    const own = cloud.zones.find((one) => one.name === zone)?.servers.find((server) => server.host === id);
    return own ? own.name.slice(0, -zone.length - 1) : "the usual name";
  };
  // Whether a host of the cloud answers for the name in DNS.
  const zoned = (name: string) => cloud.hosts.some((host) => host.zones.some((zone) => name === zone || name.endsWith(`.${zone}`)));
  const trouble = (way: { name: string; host: string }) =>
    agentOn(cloud, way.host)?.facts?.ways.find((found) => found.name === way.name)?.problem;
  const shut = (port: { outside: number; host: string }) =>
    agentOn(cloud, port.host)?.facts?.ports.find((found) => found.port === port.outside)?.problem;
  // The next number nobody has at that host, from one everybody may have.
  const unused = (host: string) => {
    const taken = [...cloud.vms.filter((other) => other.id !== id).flatMap((other) => other.ports), ...vm.ports];
    let port = 2222;
    while (taken.some((other) => other.host === host && other.outside === port)) port += 1;
    return port;
  };
  const guest = $derived(id && kind === "vm" ? guestOf(cloud, id) : undefined);

  function wanted(): NewVm {
    return {
      name: vm.name,
      system: vm.system,
      arch: vm.arch,
      cpus: vm.cpus,
      memory_mib: Math.round(vm.memory * 1024),
      disk_gib: vm.disk,
      host: vm.host || null,
      networks: vm.networks,
      ssh_keys: vm.keys.split("\n").filter((key) => key.trim()),
      recipe: vm.recipe || null,
      ways: vm.ways,
      ports: vm.ports,
    };
  }

  type Answer = Said & { data?: { id: string } | undefined };

  function ask(): Promise<Answer> {
    const params = { path: { id: id ?? "" } };
    if (kind === "network") {
      const body = { name: network.name, cidr: network.cidr || null, closed: !network.open, outside: network.outside };
      return id ? api.PUT("/api/v1/networks/{id}", { params, body }) : api.POST("/api/v1/networks", { body });
    }
    if (kind === "host") {
      const names = listed.map((zone) => [zone, (called[zone] ?? "").split(/[\s,]+/).filter(Boolean)] as const);
      const body = {
        ...host,
        ipv6: host.endpoint ? host.ipv6 : null,
        zones: listed,
        name_servers: Object.fromEntries(names.filter(([, names]) => names.length)),
      };
      return id ? api.PUT("/api/v1/hosts/{id}", { params, body }) : api.POST("/api/v1/hosts", { body });
    }
    const body = wanted();
    return id ? api.PUT("/api/v1/vms/{id}", { params, body }) : api.POST("/api/v1/vms", { body });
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
    const kept = planned?.power ? " Its host stops it; the virtual machine and its data stay there." : "";
    if (!id || !confirm(`Remove this ${title[kind]} from the plan?${kept}`)) return;
    const params = { path: { id } };
    const action = (): Promise<Answer> => {
      if (kind === "network") return api.DELETE("/api/v1/networks/{id}", { params });
      if (kind === "host") return api.DELETE("/api/v1/hosts/{id}", { params });
      return api.DELETE("/api/v1/vms/{id}", { params });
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
    {:else if kind === "host"}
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
          <label>
            Zones of DNS it answers for, one per line
            <textarea bind:value={form.draft.zones} rows="2" spellcheck="false" autocapitalize="off" placeholder="cloud.example.org"></textarea>
            <small>Every web address below a zone then works without an entry of its own. Records for mail and others: below, once it is saved. The same zone at another host too makes that one its second name server.</small>
          </label>
          {#each listed as zone (zone)}
            <label>
              Name servers of {zone} at this host
              <input
                bind:value={called[zone]}
                maxlength="300"
                spellcheck="false"
                autocapitalize="off"
                placeholder={usual(zone)}
              />
              <small>Empty for the usual name. Two, such as <code>ns1 ns2</code>, for a registrar that asks for two: both lead here, so they are down together.</small>
            </label>
          {/each}
        {/if}
        {#if the.host()?.link}<p><small>Its address among the hosts: {the.host()?.link?.address}</small></p>{/if}
      {/if}
    {:else}
      <label>Name <input bind:value={vm.name} required maxlength="63" placeholder="web" /></label>
      <div class="pair">
        <label>
          System
          <select bind:value={vm.system} disabled={fixed} onchange={() => vm.system === "macos" && (vm.arch = "aarch64")}>
            <option value="nixos">NixOS</option>
            <option value="macos">macOS</option>
          </select>
        </label>
        <label>
          Architecture
          <select bind:value={vm.arch} disabled={fixed || vm.system === "macos"}>
            <option value="x86_64">x86_64</option>
            <option value="aarch64">aarch64</option>
            <option value="riscv64">riscv64</option>
          </select>
        </label>
      </div>
      <div class="pair">
        <label>CPUs <input type="number" bind:value={vm.cpus} min="1" max="256" required /></label>
        <label>Memory, GiB <input type="number" bind:value={vm.memory} min="0.5" step="0.5" required /></label>
        <label>Disk, GiB <input type="number" bind:value={vm.disk} min="1" required /></label>
      </div>
      <label>
        Host
        <select bind:value={vm.host} disabled={fixed}>
          <option value="">not placed</option>
          {#each cloud.hosts as other (other.id)}
            <option value={other.id} disabled={!runs(other, vm)}>{other.name}</option>
          {/each}
        </select>
      </label>
      <label>
        Recipe
        <input
          bind:value={vm.recipe}
          disabled={fixed}
          list="recipes"
          maxlength="200"
          spellcheck="false"
          placeholder="omaflake.nixos.neovim-minimal"
        />
        <small>What its host makes it from: a recipe of omaflake or an image of the hypervisor. Needed to start it from here.</small>
      </label>
      <datalist id="recipes">
        {#each recipes as recipe (recipe.id)}
          <option value={recipe.id}>{recipe.built ? "" : "its image is built at the first start"}</option>
        {/each}
      </datalist>
      <div class="group" role="group" aria-label="Networks">
        <span>Networks</span>
        {#each cloud.networks as other (other.id)}
          {@const address = the.vm()?.interfaces.find((i) => i.network === other.id)?.address}
          <label class="check">
            <input type="checkbox" bind:group={vm.networks} value={other.id} />
            {other.name} <small>{address ?? other.cidr}</small>
          </label>
        {:else}
          <small>There is no network yet.</small>
        {/each}
        {#if onHypervisor}
          <small>
            {#if vm.networks.length}
              Machines in the same network reach each other, by name too; on different hosts only if those are linked. The first network is the way out, and says what is reached there.
            {:else}
              Without a network it reaches the outside, and no other machine.
            {/if}
            {#if fixed}A change counts from the next time it is started here.{/if}
          </small>
        {/if}
      </div>
      <div class="group" role="group" aria-label="Web addresses">
        <span>Web addresses</span>
        {#each vm.ways as way, at (at)}
          <div class="way">
            <input bind:value={way.name} required maxlength="253" spellcheck="false" autocapitalize="off" placeholder="www.example.org" aria-label="Domain name" />
            <input type="number" bind:value={way.port} min="1" max="65535" required aria-label="Port in the machine" />
            {#if gates.length > 1}
              <select bind:value={way.host} aria-label="Through">
                {#each gates as gate (gate.id)}<option value={gate.id}>{gate.name}</option>{/each}
              </select>
            {/if}
            <button type="button" class="plain" onclick={() => vm.ways.splice(at, 1)} aria-label="Remove {way.name}">×</button>
          </div>
          {@const wrong = trouble(way)}
          {#if wrong}<p class="error">No certificate: {wrong}</p>{/if}
          {#if !zoned(way.name)}<small>Its DNS entry has to lead to {entry(way.host)}.</small>{/if}
        {/each}
        {#if gates.length}
          <button type="button" onclick={() => vm.ways.push({ name: "", port: 80, host: gates[0]!.id })}>Add a web address</button>
          <small>
            Everybody on the internet reaches the machine there, at this port, with HTTPS. The certificate is made by itself and makes the
            name public.
          </small>
        {:else}
          <small>To reach it from outside, a host everybody reaches is needed first, such as a gateway.</small>
        {/if}
      </div>
      {#if gates.length || vm.ports.length}
        <div class="group" role="group" aria-label="Ports from outside">
          <span>Ports from outside</span>
          {#each vm.ports as port, at (at)}
            <div class="way port">
              <input type="number" bind:value={port.outside} min="1" max="65535" required aria-label="Port outside" />
              {#if gates.length > 1}
                <select bind:value={port.host} aria-label="Of">
                  {#each gates as gate (gate.id)}<option value={gate.id}>{gate.name}</option>{/each}
                </select>
              {/if}
              <span aria-hidden="true">→</span>
              <input type="number" bind:value={port.inside} min="1" max="65535" required aria-label="Port in the machine" />
              <button type="button" class="plain" onclick={() => vm.ports.splice(at, 1)} aria-label="Remove port {port.outside}">×</button>
            </div>
            {@const wrong = shut(port)}
            {#if wrong}<p class="error">Closed: {wrong}</p>{/if}
            <small>Reached at {entry(port.host)}, port {port.outside}.</small>
            <label class="check"><input type="checkbox" bind:checked={port.proxy} /> Tell the machine who connects (PROXY protocol; it has to expect that)</label>
          {/each}
          {#if gates.length}
            <button type="button" onclick={() => vm.ports.push({ host: gates[0]!.id, outside: unused(gates[0]!.id), inside: 22, proxy: false })}>Add a port</button>
            <small>For what is not a web page, such as Git over SSH: everybody on the internet reaches the machine there, over TCP.</small>
          {/if}
        </div>
      {/if}
      <label>
        SSH keys, one per line
        <textarea bind:value={vm.keys} rows="3" spellcheck="false" placeholder="ssh-ed25519 …"></textarea>
      </label>
    {/if}
  </fieldset>
</form>

{#if planned}
  <Power {cloud} vm={planned} editable={role !== "viewer"} {done} />
  <Access {cloud} vm={planned} {select} />
{/if}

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
  {#each cloud.hosts.find((host) => host.id === id)?.zones ?? [] as zone (zone)}
    <Records {cloud} {zone} {done} />
  {/each}
  <HostAgent {cloud} host={id} {done} />
{/if}

{#if kind === "vm" && id}
  <section>
    <h3>Agent</h3>
    {#if guest}
      <dl>
        <dt>State</dt>
        <dd>
          {guest.online ? "online" : "offline"}{guest.online && !guest.settled && !guest.problem ? ", settings on their way" : ""}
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
      <p>Nothing has joined as this machine yet.</p>
    {/if}
    {#if role === "admin"}<Invite vm={id} available={cloud.agents} again={!!guest} />{/if}
  </section>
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
  .way {
    display: flex;
    gap: 0.35rem;
  }
  .way input:first-child {
    flex: 1;
    /* Its own width would widen the panel. */
    width: 0;
    min-width: 0;
  }
  .port {
    align-items: center;
  }
  .port input:first-child {
    flex: none;
  }
  .way input[type="number"] {
    width: 5rem;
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
