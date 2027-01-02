<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- All names others use: zones with the web addresses in them, and web addresses whose domain is managed elsewhere. -->
<script lang="ts">
  import type { Cloud, Selection } from "./api";
  import { messages } from "./messages";
  import State from "./State.svelte";
  import Table, { type Column } from "./Table.svelte";
  import { certified, delegated, hostName, leads, recordsIn, secured, zoneOf, type Says } from "./zones";

  let { cloud, selection, select }: { cloud: Cloud; selection: Selection; select: (selection: Selection, open: boolean) => void } = $props();

  type Row = { id: string; kind: "zone" | "way"; name: string; place: string; below: boolean; sub: string; dns: Says; certificate?: Says; dnssec?: Says };

  const wanting = $derived(new Set(messages(cloud).flatMap(({ about }) => (about?.kind === "zone" || about?.kind === "way" ? `${about.kind} ${about.id}` : []))));
  const many = (count: number, one: string) => `${count} ${one}${count === 1 ? "" : "s"}`;
  const rows = $derived<Row[]>([
    ...cloud.zones.map((zone) => ({
      id: `zone ${zone.name}`,
      kind: "zone" as const,
      name: zone.name,
      place: zone.name,
      below: false,
      sub: `zone · ${many(recordsIn(cloud, zone.name).length, "record")} · ${[...new Set(zone.servers.map(({ host }) => hostName(cloud, host)))].join(", ")}`,
      dns: delegated(zone),
      dnssec: secured(cloud, zone),
    })),
    ...cloud.ways.map((way) => {
      const zone = zoneOf(cloud, way.name);
      const vm = cloud.vms.find(({ id }) => id === way.vm);
      const port = vm?.ways.find(({ name }) => name === way.name)?.port;
      return {
        id: `way ${way.name}`,
        kind: "way" as const,
        name: way.name,
        // Below its zone.
        place: zone ? `${zone.name} ${way.name}` : way.name,
        below: !!zone,
        sub: `leads to ${vm?.name ?? "?"}${port ? `, port ${port}` : ""}`,
        dns: leads(way),
        certificate: certified(way),
      };
    }),
  ]);
  const selected = $derived(selection?.kind === "zone" || selection?.kind === "way" ? `${selection.kind} ${selection.id}` : null);

  function pick(id: string, open: boolean) {
    const row = rows.find((row) => row.id === id)!;
    select({ kind: row.kind, id: row.name }, open);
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
    empty="No domain yet. Add a zone that your hosts answer for, or a web address at a machine."
  />
  <p><small>A web address is added at the machine it leads to. In a zone here it gets its entry by itself; else it is made where its domain is managed.</small></p>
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
