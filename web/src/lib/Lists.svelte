<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan as lists: machines, networks, rules and hosts, each with what tells them apart. What is selected is the same as in
     the designer. -->
<script lang="ts">
  import { SYSTEMS, hostState, opens, stateOf, type Cloud, type Drawn, type Host, type Network, type Rule, type Selection, type Vm } from "./api";
  import { OUTSIDE, needless, services, title } from "./rules";
  import Icon from "./Icon.svelte";
  import State from "./State.svelte";
  import { openConsole } from "./terminal/consoles.svelte";
  import Table, { type Column } from "./Table.svelte";
  import { reached } from "./zones";

  let {
    cloud,
    kinds,
    selection,
    select,
  }: {
    cloud: Cloud;
    /** What is listed, one below the other. */
    kinds: Drawn[];
    selection: Selection;
    /** `open`: with its properties. */
    select: (selection: Selection, open: boolean) => void;
  } = $props();

  const LABELS: Record<Drawn, string> = { vm: "Machines", network: "Networks", rule: "Rules", host: "Hosts" };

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

{#snippet machineState(vm: Vm)}
  <span class="how">
    <State state={stateOf(cloud, vm)} />
    {#if opens(cloud, vm.id)}
      <button class="sign" aria-label="Console of {vm.name}" title="Console" onclick={(event) => (event.stopPropagation(), openConsole(vm.id))}><Icon sign="terminal" /></button>
    {/if}
  </span>
{/snippet}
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

<div class="lists">
  {#each kinds as kind (kind)}
    {@const selected = selection?.kind === kind ? selection.id : null}
    {@const pick = (id: string, open: boolean) => select({ kind, id }, open)}
    <section aria-label={LABELS[kind]}>
      {#if kinds.length > 1}<h2>{LABELS[kind]}</h2>{/if}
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
            { key: "endpoint", label: "Reached at", value: (host) => reached(cloud, host) || "–" },
          ] satisfies Column<Host>[]}
          sub={(host) => `${system(host)} · ${host.driver === "gateway" ? "gateway" : many(placed(host))}`}
          {selected}
          select={pick}
          empty="No host is planned yet. Machines run on one."
        />
      {/if}
    </section>
  {/each}
</div>

<style>
  .how {
    display: inline-flex;
    gap: 0.5rem;
    align-items: center;
  }
  .how button {
    min-height: 1.5rem;
    margin-block: -0.2rem;
  }
  .lists {
    display: grid;
    gap: 1.75rem;
    align-content: start;
    min-width: 0;
    overflow-y: auto;
    padding: 1rem;
    container-type: inline-size;
  }
  section {
    display: grid;
    gap: 0.75rem;
    min-width: 0;
  }
</style>
