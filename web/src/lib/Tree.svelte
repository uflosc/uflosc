<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- All of the cloud as a tree, to find something and go there: hosts with their machines, networks, domains and devices. The arrows move in it, left and
     right fold, Enter opens. -->
<script lang="ts">
  import { hostState, stateOf, type Cloud, type Kind, type Selection } from "./api";
  import { fold, folded } from "./frame.svelte";
  import { messages } from "./messages";
  import { zoneNames, zoneOf } from "./zones";
  import Icon, { type Sign } from "./Icon.svelte";

  let {
    cloud,
    selection,
    search,
    select,
  }: { cloud: Cloud; selection: Selection; search: string; select: (selection: Selection) => void } = $props();

  type Row = { kind: Kind; id: string; name: string; level: 1 | 2; state?: string; sign?: Sign; more: string; open?: boolean };

  const words = $derived(search.toLowerCase().split(/\s+/).filter(Boolean));
  const fits = (...texts: string[]) => words.every((word) => texts.join(" ").toLowerCase().includes(word));
  const wrong = $derived(new Set(messages(cloud).flatMap(({ state, about }) => (state === "problem" && about?.id ? about.id : []))));
  const rows = $derived.by(() => {
    const all: Row[] = [];
    const machine = (vm: Cloud["vms"][number], level: 1 | 2): Row => {
      const state = stateOf(cloud, vm);
      return { kind: "vm", id: vm.id, name: vm.name, level, state, more: level === 1 ? "not placed" : state === "running" || state === "online" ? "" : state };
    };
    const machineFits = (vm: Cloud["vms"][number]) =>
      fits(vm.name, ...vm.interfaces.map((at) => at.address), ...vm.ways.map((way) => way.name));
    for (const host of cloud.hosts) {
      const own = cloud.vms.filter((vm) => vm.host === host.id);
      const found = fits(host.name) ? own : own.filter(machineFits);
      if (!found.length && !fits(host.name)) continue;
      // What is searched for is in sight, folded or not.
      const open = !!words.length || !folded(host.id);
      const more = host.driver === "gateway" ? "gateway" : "";
      all.push({ kind: "host", id: host.id, name: host.name, level: 1, state: hostState(cloud, host.id), more, ...(own.length && { open }) });
      if (open) all.push(...found.map((vm) => machine(vm, 2)));
    }
    all.push(...cloud.vms.filter((vm) => !vm.host && machineFits(vm)).map((vm) => machine(vm, 1)));
    for (const { id, name, cidr } of cloud.networks)
      if (fits(name, cidr)) all.push({ kind: "network", id, name, level: 1, sign: "networks", more: cidr });
    const sign = (id: string) => (wrong.has(id) ? { state: "problem" } : { sign: "domains" as const });
    const below = [
      ...cloud.ways.map(({ name }) => ({ kind: "way" as const, id: name, name, names: [name], more: "" })),
      // One row, where its first name is.
      ...cloud.redirects.map(({ id, names }) => ({ kind: "redirect" as const, id, name: names[0] ?? "", names, more: names.length > 1 ? `+${names.length - 1}` : "" })),
      ...cloud.dynamics.map(({ id, name }) => ({ kind: "dynamic" as const, id, name, names: [name], more: "" })),
      ...(cloud.updates ? [{ kind: "reports" as const, id: cloud.updates.name, name: cloud.updates.name, names: [cloud.updates.name], more: "" }] : []),
    ].map((one) => ({ ...one, zone: zoneOf(cloud, one.name)?.name }));
    const row = ({ kind, id, name, more }: (typeof below)[number], level: 1 | 2): Row => ({ kind, id, name, level, ...sign(id), more });
    for (const name of zoneNames(cloud)) {
      const own = below.filter(({ zone }) => zone === name);
      const found = fits(name) ? own : own.filter((one) => fits(...one.names));
      if (!found.length && !fits(name)) continue;
      const open = !!words.length || !folded(name);
      all.push({ kind: "zone", id: name, name, level: 1, ...sign(name), more: cloud.copies.some(({ zone }) => zone === name) ? "elsewhere" : "", ...(own.length && { open }) });
      if (open) all.push(...found.map((one) => row(one, 2)));
    }
    all.push(...below.filter(({ names, zone }) => !zone && fits(...names)).map((one) => row(one, 1)));
    for (const { id, name, address } of cloud.devices) if (fits(name, address)) all.push({ kind: "device", id, name, level: 1, sign: "devices", more: "" });
    return all;
  });

  const KINDS: Record<Kind, string> = {
    vm: "machine",
    host: "host",
    network: "network",
    rule: "rule",
    zone: "zone",
    way: "web address",
    redirect: "redirect",
    dynamic: "device that reports",
    reports: "where devices report",
    device: "device",
    vpn: "the designer, for devices",
  };
  let tree = $state<HTMLElement>();
  // The one the Tab key leads to: where somebody was, else what is selected.
  let last = $state("");
  // A zone and a web address may have the same name.
  const keyOf = ({ kind, id }: { kind: Kind; id: string | null }) => `${kind} ${id}`;
  const current = $derived((rows.find((row) => keyOf(row) === last) ?? rows.find((row) => selection && keyOf(row) === keyOf(selection)) ?? rows[0]));

  function go(to: Row | undefined) {
    if (!to) return;
    last = keyOf(to);
    tree?.querySelector<HTMLElement>(`[data-id="${CSS.escape(keyOf(to))}"]`)?.focus();
  }

  function key(event: KeyboardEvent, row: Row, at: number) {
    const open = () => select({ kind: row.kind, id: row.id });
    const moves: Record<string, () => void> = {
      ArrowDown: () => go(rows[at + 1]),
      ArrowUp: () => go(rows[at - 1]),
      Home: () => go(rows[0]),
      End: () => go(rows.at(-1)),
      ArrowRight: () => (row.open === false ? fold(row.id, false) : row.open && go(rows[at + 1])),
      ArrowLeft: () => (row.open ? fold(row.id, true) : row.level === 2 && go(rows.slice(0, at).findLast(({ level }) => level === 1))),
      Enter: open,
      " ": open,
    };
    const move = moves[event.key];
    if (!move) return;
    event.preventDefault();
    move();
  }
</script>

<div class="tree" role="tree" aria-label="The cloud" bind:this={tree}>
  {#each rows as row, at (keyOf(row))}
    <div
      role="treeitem"
      data-id={keyOf(row)}
      aria-level={row.level}
      aria-expanded={row.open}
      aria-selected={!!selection && keyOf(selection) === keyOf(row)}
      aria-label="{row.name}, {KINDS[row.kind]}{row.state ? `, ${row.state}` : ""}"
      tabindex={row === current ? 0 : -1}
      class:below={row.level === 2}
      onclick={() => ((last = keyOf(row)), select({ kind: row.kind, id: row.id }))}
      onkeydown={(event) => key(event, row, at)}
    >
      <!-- For the pointer; with the keyboard the arrows fold. -->
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <span
        class="fold"
        aria-hidden="true"
        onclick={(event) => row.open !== undefined && (event.stopPropagation(), fold(row.id, row.open))}
      >{row.open === undefined ? "" : row.open ? "▾" : "▸"}</span>
      {#if row.state}<span class="dot {row.state}"></span>{:else if row.sign}<Icon sign={row.sign} />{/if}
      <span class="name">{row.name}</span>
      <small>{row.more}</small>
    </div>
  {:else}
    <p>{search ? "Nothing found." : "Nothing planned yet."}</p>
  {/each}
</div>

<style>
  .tree {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 0.4rem 0.5rem;
  }
  [role="treeitem"] {
    display: flex;
    gap: 0.45rem;
    align-items: center;
    height: 1.8rem;
    padding-right: 0.5rem;
    border-radius: 3px;
    cursor: pointer;
    white-space: nowrap;
  }
  .below {
    padding-left: 1rem;
  }
  [role="treeitem"]:hover {
    background: var(--hover);
  }
  [aria-selected="true"],
  [aria-selected="true"]:hover {
    background: var(--tint);
    box-shadow: inset 2px 0 var(--accent);
  }
  [role="treeitem"]:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .fold {
    flex: none;
    width: 1.1rem;
    color: var(--muted-text);
    font-size: 0.8rem;
    line-height: 1.8rem;
    text-align: end;
  }
  [role="treeitem"] > :global(.icon) {
    width: 13px;
    height: 13px;
    margin-inline: -2px;
    color: var(--muted-text);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  small {
    flex: 0 9999 auto;
    min-width: 0;
    margin-left: auto;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  p {
    padding: 0.4rem 0.5rem;
    color: var(--muted-text);
  }
  @media (max-width: 900px) {
    [role="treeitem"] {
      height: 2.4rem;
    }
  }
</style>
