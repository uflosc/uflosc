<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan as lists: machines, networks, rules and hosts, each with what tells them apart. What is selected is the same as in
     the designer. -->
<script lang="ts" module>
  import type { Kind } from "./api";

  // The list that was open last.
  let kind = $state<Kind>("vm");
</script>

<script lang="ts">
  import { SYSTEMS, hostState, stateOf, type Cloud, type Host, type Network, type Rule, type Selection, type Vm } from "./api";
  import { OUTSIDE, needless, services, title } from "./rules";
  import State from "./State.svelte";
  import Table, { type Column } from "./Table.svelte";

  let { cloud, selection, select }: { cloud: Cloud; selection: Selection; select: (selection: Selection) => void } = $props();

  // Whatever is selected elsewhere is in sight here too.
  $effect(() => {
    if (selection) kind = selection.kind;
  });

  const operator = $derived(cloud.me.role !== "viewer");
  const kinds = $derived<{ kind: Kind; label: string; one: string; count: number; add: boolean }[]>([
    { kind: "vm", label: "Machines", one: "machine", count: cloud.vms.length, add: operator },
    { kind: "network", label: "Networks", one: "network", count: cloud.networks.length, add: operator },
    { kind: "rule", label: "Rules", one: "rule", count: cloud.rules.length, add: operator },
    { kind: "host", label: "Hosts", one: "host", count: cloud.hosts.length, add: cloud.me.role === "admin" },
  ]);
  const open = $derived(kinds.find((one) => one.kind === kind)!);
  const selected = $derived(selection?.kind === kind ? selection.id : null);
  const pick = (id: string) => select({ kind, id });

  const DRIVERS: Record<Host["driver"], string> = { omaflake: "omaflake", hypervisor: "uflosc", gateway: "nothing: a gateway" };
  const hostOf = (vm: Vm) => cloud.hosts.find((host) => host.id === vm.host)?.name ?? "not placed";
  const networkName = (id: string) => cloud.networks.find((network) => network.id === id)?.name ?? "?";
  const size = (vm: Vm) => `${vm.cpus} CPU · ${vm.memory_mib / 1024} GiB · ${vm.disk_gib} GiB disk`;
  const inNetworks = (vm: Vm) => vm.interfaces.map((at) => `${networkName(at.network)} ${at.address}`).join(", ") || "none";
  const fromOutside = (vm: Vm) => [...vm.ways.map((way) => way.name), ...vm.ports.map((port) => `port ${port.outside}`)].join(", ") || "–";
  const members = (network: Network) => cloud.vms.filter((vm) => vm.interfaces.some((at) => at.network === network.id)).length;
  const placed = (host: Host) => cloud.vms.filter((vm) => vm.host === host.id).length;
  const counts = (rule: Rule) => {
    const open = needless(cloud, rule.from, rule.to);
    return open ? `not needed: ${open.name} is open` : "yes";
  };
  const system = (host: Host) => `${host.system === "macos" ? "macOS" : "Linux"} · ${host.arch}`;
  const many = (count: number) => `${count} machine${count === 1 ? "" : "s"}`;
</script>

{#snippet machineState(vm: Vm)}<State state={stateOf(cloud, vm)} />{/snippet}
{#snippet stateOfHost(host: Host)}<State state={hostState(cloud, host.id)} />{/snippet}
{#snippet addresses(vm: Vm)}
  {#each vm.interfaces as at (at.network)}<div>{networkName(at.network)} <small>{at.address}</small></div>{:else}–{/each}
{/snippet}
{#snippet outside(vm: Vm)}
  {#each vm.ways as way (way.name)}<div>{way.name}</div>{/each}
  {#each vm.ports as port (`${port.host} ${port.outside}`)}<div>port {port.outside} <small>→ {port.inside}</small></div>{/each}
  {#if !vm.ways.length && !vm.ports.length}–{/if}
{/snippet}
{#snippet sizes(vm: Vm)}{vm.cpus} CPU · {vm.memory_mib / 1024} GiB<br /><small>{vm.disk_gib} GiB disk</small>{/snippet}
{#snippet add()}
  {#if open.add}<button class="main" onclick={() => select({ kind, id: null })}>Add a {open.one}</button>{/if}
{/snippet}

<section class="lists" aria-label="The cloud as lists">
  <div class="choice" role="group" aria-label="What is listed">
    {#each kinds as one (one.kind)}
      <button aria-pressed={one.kind === kind} onclick={() => (kind = one.kind)}>{one.label} <small>{one.count}</small></button>
    {/each}
  </div>

  {#if kind === "vm"}
    <Table
      name="vm"
      label="Machines"
      rows={cloud.vms}
      columns={[
        { key: "name", label: "Name", value: (vm) => vm.name },
        { key: "state", label: "State", value: (vm) => stateOf(cloud, vm), cell: machineState, stays: true },
        { key: "host", label: "Host", value: hostOf },
        { key: "size", label: "Size", value: size, cell: sizes },
        { key: "networks", label: "Networks", value: inNetworks, cell: addresses },
        { key: "outside", label: "From outside", value: fromOutside, cell: outside },
      ] satisfies Column<Vm>[]}
      sub={(vm) => `${hostOf(vm)} · ${SYSTEMS[vm.system]} · ${size(vm)}`}
      filter={{ label: "Host", of: hostOf }}
      {selected}
      select={pick}
      empty="No machine is planned yet."
      actions={add}
    />
  {:else if kind === "network"}
    <Table
      name="network"
      label="Networks"
      rows={cloud.networks}
      columns={[
        { key: "name", label: "Name", value: (network) => network.name },
        { key: "cidr", label: "Addresses", value: (network) => network.cidr, stays: true },
        { key: "machines", label: "Machines", value: members },
        { key: "inside", label: "Among each other", value: (network) => (network.closed ? "by rules only" : "everything") },
        { key: "outside", label: "Reaches outside", value: (network) => OUTSIDE[network.outside ?? "all"] },
      ] satisfies Column<Network>[]}
      sub={(network) => `${many(members(network))} · ${network.closed ? "closed" : "open"}`}
      {selected}
      select={pick}
      empty="There is no network yet. Machines in the same one reach each other."
      actions={add}
    />
  {:else if kind === "rule"}
    <Table
      name="rule"
      label="Rules"
      rows={cloud.rules}
      columns={[
        { key: "name", label: "Who reaches whom", value: (rule) => title(cloud, rule) },
        { key: "services", label: "With what", value: services, stays: true },
        { key: "note", label: "What for", value: (rule) => rule.note || "–" },
        { key: "counts", label: "Counts", value: counts },
      ] satisfies Column<Rule>[]}
      sub={(rule) => [rule.note, needless(cloud, rule.from, rule.to) && counts(rule)].filter(Boolean).join(" · ")}
      {selected}
      select={pick}
      empty="None: machines reach each other in open networks only."
      actions={add}
    />
  {:else}
    <Table
      name="host"
      label="Hosts"
      rows={cloud.hosts}
      columns={[
        { key: "name", label: "Name", value: (host) => host.name },
        { key: "state", label: "State", value: (host) => hostState(cloud, host.id), cell: stateOfHost, stays: true },
        { key: "system", label: "System", value: system },
        { key: "driver", label: "Runs machines with", value: (host) => DRIVERS[host.driver] },
        { key: "machines", label: "Machines", value: placed },
        { key: "endpoint", label: "Reached at", value: (host) => host.link?.endpoint || "–" },
      ] satisfies Column<Host>[]}
      sub={(host) => `${system(host)} · ${host.driver === "gateway" ? "gateway" : many(placed(host))}`}
      {selected}
      select={pick}
      empty="No host is planned yet. Machines run on one."
      actions={add}
    />
  {/if}
</section>

<style>
  .lists {
    display: grid;
    gap: 0.9rem;
    align-content: start;
    min-width: 0;
    overflow-y: auto;
    padding: 1rem;
    container-type: inline-size;
  }
  .choice {
    justify-self: start;
  }
  @container (max-width: 26rem) {
    .choice small {
      display: none;
    }
  }
</style>
