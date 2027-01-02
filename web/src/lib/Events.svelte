<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What happened by itself, newest first: who came and went, and what went wrong. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, when, type Cloud, type Event, type Selection } from "./api";
  import { redirectOf, zoneNames } from "./zones";

  let { cloud, select }: { cloud: Cloud; select: (selection: Selection) => void } = $props();

  const KEPT = 500;
  let all = $state.raw<Event[]>([]);
  let read = $state(false);
  let problem = $state("");

  // Asked for what is new whenever the cloud was read.
  $effect(() => {
    void cloud;
    let old = false;
    const after = untrack(() => all[0]?.id);
    api.GET("/api/v1/events", { params: { query: { after, limit: KEPT } } }).then(
      ({ data }) => {
        if (old) return;
        problem = data ? "" : "The events cannot be read.";
        if (!data) return;
        read = true;
        if (data.length) all = [...data.toReversed(), ...all].slice(0, KEPT);
      },
      () => old || (problem = "The server cannot be reached."),
    );
    return () => (old = true);
  });

  const SAYS: Record<Event["state"], string> = {
    online: "reports",
    offline: "does not report any more",
    working: "is being worked on",
    running: "runs",
    stopped: "is off",
    gone: "is not on the host any more",
    problem: "has a problem",
    solved: "is fine again",
  };
  const DOTS: Partial<Record<Event["state"], string>> = { solved: "online", gone: "stopped" };

  const hostOf = (event: Event) => cloud.hosts.find(({ id }) => id === event.host)?.name;

  /** Where it is in the plan, if it still is. */
  function place({ about, host }: Event): Selection {
    const told = about.kind === "announcement" && cloud.announcements.find(({ name }) => name === about.id);
    if (told) return { kind: "host", id: told.host };
    const vm = {
      host: undefined,
      announcement: undefined,
      vm: cloud.vms.find(({ id }) => id === about.id)?.id,
      guest: cloud.guests.find(({ id }) => id === about.id)?.vm,
      way: undefined,
      zone: undefined,
      port: cloud.vms.find(({ ports }) => ports.some((port) => port.host === host && `${port.outside}` === about.id))?.id,
    }[about.kind];
    const sent = about.kind === "way" && redirectOf(cloud, about.id);
    if (sent) return { kind: "redirect", id: sent.id };
    if (about.kind === "way") return cloud.ways.some(({ name }) => name === about.id) ? { kind: "way", id: about.id } : null;
    if (about.kind === "zone") return zoneNames(cloud).includes(about.id) ? { kind: "zone", id: about.id } : null;
    if (vm) return { kind: "vm", id: vm };
    return about.kind === "host" && cloud.hosts.some(({ id }) => id === about.id) ? { kind: "host", id: about.id } : null;
  }
</script>

{#if problem}<p class="error" role="alert">{problem}</p>{/if}
<ul>
  {#each all as event (event.id)}
    {@const to = place(event)}
    {@const host = event.about.kind === "host" ? "" : hostOf(event)}
    {@const name = event.about.kind === "port" ? `Port ${event.about.name}` : event.about.name}
    <li>
      <small>{when(event.time_ms)}</small>
      <span class="dot {DOTS[event.state] ?? event.state}"></span>
      {#if to}<button class="link" onclick={() => select(to)}>{name}</button>{:else}<strong>{name}</strong>{/if}
      <span>{event.text ?? SAYS[event.state]}{#if host}<small>&ensp;on {host}</small>{/if}</span>
    </li>
  {:else}
    {#if read}<li class="none">Nothing since the management layer started.</li>{/if}
  {/each}
</ul>

<style>
  ul {
    display: grid;
    grid-template-columns: auto auto minmax(6rem, 13rem) 1fr;
    gap: 0 0.6rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: subgrid;
    grid-column: 1 / -1;
    row-gap: 0.1rem;
    align-items: baseline;
    padding: 0.35rem 0;
    border-bottom: 1px solid var(--border);
    overflow-wrap: anywhere;
  }
  li:last-child {
    border: 0;
  }
  button {
    font-weight: 600;
  }
  .none {
    display: block;
    color: var(--muted-text);
  }
  @media (max-width: 900px) {
    ul {
      grid-template-columns: auto 1fr auto;
    }
    li > small {
      grid-area: 1 / 3;
      justify-self: end;
    }
    li > .dot {
      grid-area: 1 / 1;
    }
    li > span:last-child {
      grid-column: 2 / -1;
    }
  }
</style>
