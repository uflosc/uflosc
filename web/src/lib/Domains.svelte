<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- All names others use: zones with the web addresses in them, and web addresses whose domain is managed elsewhere. -->
<script lang="ts">
  import type { Cloud, Kind, Selection } from "./api";
  import { messages } from "./messages";
  import State from "./State.svelte";
  import Table, { type Column } from "./Table.svelte";
  import { certified, delegated, fetched, hostName, leads, recordsIn, reported, secured, zoneOf, type Says } from "./zones";

  let { cloud, selection, select }: { cloud: Cloud; selection: Selection; select: (selection: Selection, open: boolean) => void } = $props();

  type Row = { id: string; /** What it goes by. */ of: string; kind: Kind; name: string; place: string; below: boolean; sub: string; dns: Says; certificate?: Says; dnssec?: Says };

  const wanting = $derived(new Set(messages(cloud).flatMap(({ about, name }) => (about ? `${about.kind} ${about.id}${about.kind === "redirect" ? ` ${name}` : ""}` : []))));
  const many = (count: number, one: string) => `${count} ${one}${count === 1 ? "" : "s"}`;
  /** Below its zone, if it is in one here. */
  const below = (name: string) => {
    const zone = zoneOf(cloud, name);
    return { place: zone ? `${zone.name} ${name}` : name, below: !!zone };
  };
  const rows = $derived<Row[]>([
    ...cloud.zones.map((zone) => ({
      id: `zone ${zone.name}`,
      of: zone.name,
      kind: "zone" as const,
      name: zone.name,
      place: zone.name,
      below: false,
      sub: `zone · ${many(recordsIn(cloud, zone.name).length, "record")} · ${[...new Set(zone.servers.map(({ host }) => hostName(cloud, host)))].join(", ")}`,
      dns: delegated(zone),
      dnssec: secured(cloud, zone),
    })),
    ...cloud.copies.map((copy) => ({
      id: `zone ${copy.zone}`,
      of: copy.zone,
      kind: "zone" as const,
      name: copy.zone,
      place: copy.zone,
      below: false,
      sub: `zone, managed elsewhere · ${copy.hosts.map(({ host }) => hostName(cloud, host)).join(", ")}`,
      dns: fetched(cloud, copy),
    })),
    ...cloud.ways.map((way) => {
      const vm = cloud.vms.find(({ id }) => id === way.vm);
      const port = vm?.ways.find(({ name }) => name === way.name)?.port;
      return {
        id: `way ${way.name}`,
        of: way.name,
        kind: "way" as const,
        name: way.name,
        ...below(way.name),
        sub: `leads to ${vm?.name ?? "?"}${port ? `, port ${port}` : ""}`,
        dns: leads(way),
        certificate: certified(way),
      };
    }),
    ...cloud.redirects.flatMap(({ id, target, web }) =>
      web.map((way) => ({
        id: `redirect ${id} ${way.name}`,
        of: id,
        kind: "redirect" as const,
        name: way.name,
        ...below(way.name),
        sub: `redirects to ${target}`,
        dns: leads(way),
        certificate: certified(way),
      })),
    ),
    ...cloud.dynamics.map((device) => ({
      id: `dynamic ${device.id}`,
      of: device.id,
      kind: "dynamic" as const,
      name: device.name,
      ...below(device.name),
      sub: "a device elsewhere reports its address",
      dns: reported(device),
    })),
    ...[cloud.updates].flatMap((place) =>
      place
        ? {
            id: `reports ${place.name}`,
            of: place.name,
            kind: "reports" as const,
            name: place.name,
            ...below(place.name),
            sub: `where devices report · ${hostName(cloud, place.host)}`,
            dns: leads(place),
            certificate: certified(place),
          }
        : [],
    ),
  ]);
  // A redirect has a row for every name: the one that was picked, else the first.
  let picked = $state("");
  const chosen = $derived(rows.filter(({ kind, of }) => kind === selection?.kind && of === selection.id));
  const selected = $derived((chosen.find(({ id }) => id === picked) ?? chosen[0])?.id ?? null);

  function pick(id: string, open: boolean) {
    const row = rows.find((row) => row.id === id)!;
    picked = id;
    select({ kind: row.kind, id: row.of }, open);
  }
</script>

{#snippet says(how: Says | undefined)}{#if how}<State state={how.state} says={how.says} />{:else}–{/if}{/snippet}
{#snippet dns(row: Row)}{@render says(row.dns)}{/snippet}
{#snippet certificate(row: Row)}{@render says(row.certificate)}{/snippet}
{#snippet dnssec(row: Row)}{@render says(row.dnssec)}{/snippet}

<div class="domains">
  <Table
    name="domain"
    label="Domains"
    {rows}
    columns={[
      { key: "name", label: "Domain", value: (row) => row.name, by: (row) => row.place },
      { key: "dns", label: "DNS", value: (row) => row.dns.says, cell: dns, stays: true },
      { key: "certificate", label: "Certificate", value: (row) => row.certificate?.says ?? "–", cell: certificate },
      { key: "dnssec", label: "DNSSEC", value: (row) => row.dnssec?.says ?? "–", cell: dnssec },
    ] satisfies Column<Row>[]}
    sub={(row) => row.sub}
    says
    below={(row) => row.below}
    filter={{ label: "State", of: (row) => (wanting.has(row.id) ? "needs you" : "fine") }}
    {selected}
    select={pick}
    empty="No domain yet. Add a zone that your hosts answer for, a redirect, or a web address at a machine."
  />
  <p><small>A web address is added at the machine it leads to. In a zone here it gets its entry by itself, as a redirect does; else it is made where its domain is managed.</small></p>
</div>

<style>
  .domains {
    display: grid;
    gap: 0.75rem;
    align-content: start;
    min-width: 0;
    overflow-y: auto;
    padding: 1rem;
    container-type: inline-size;
  }
</style>
