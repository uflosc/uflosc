<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The designer: the plan of the cloud in the middle, what is selected beside it. -->
<script lang="ts">
  import { api, csrf, type Cloud, type Kind, type Selection } from "./lib/api";
  import Canvas from "./lib/Canvas.svelte";
  import type { Point } from "./lib/layout";
  import Overview from "./lib/Overview.svelte";
  import Panel from "./lib/Panel.svelte";
  import RulePanel from "./lib/RulePanel.svelte";

  let cloud = $state.raw<Cloud | null>(null);
  let selection = $state<Selection>(null);
  let access = $state<"" | "login" | "refused">("");
  let problem = $state("");
  let asked = 0;

  const operator = $derived(cloud?.me.role === "operator" || cloud?.me.role === "admin");
  const kinds: { kind: Kind; label: string }[] = [
    { kind: "network", label: "Network" },
    { kind: "vm", label: "Machine" },
    { kind: "rule", label: "Rule" },
    { kind: "host", label: "Host" },
  ];

  async function load() {
    const mine = ++asked;
    try {
      const { data, error, response } = await api.GET("/api/v1/cloud");
      // An older answer never replaces a newer one.
      if (mine !== asked) return;
      access = response.status === 401 ? "login" : response.status === 403 ? "refused" : "";
      problem = data ? "" : ((error as { error?: string } | undefined)?.error ?? "");
      if (data) cloud = data;
      else if (access) cloud = null;
    } catch {
      if (mine === asked) problem = "The server cannot be reached.";
    }
    // Something somebody else removed is not selected any more.
    const all = cloud ? [...cloud.networks, ...cloud.vms, ...cloud.hosts, ...cloud.rules] : [];
    if (selection?.id && !all.some((thing) => thing.id === selection?.id)) selection = null;
  }

  async function done(created?: string) {
    await load();
    const kind = cloud?.vms.some((vm) => vm.id === created) ? "vm" : selection?.kind;
    if (created && kind) selection = { kind, id: created };
  }

  async function move(places: ({ id: string } & Point)[]) {
    const all = places.map(({ id, x, y }) => api.PUT("/api/v1/places/{id}", { params: { path: { id } }, body: { x, y } }));
    const refused = (await Promise.all(all)).find(({ error }) => error)?.error;
    await load();
    if (refused) problem = refused.error;
  }

  async function assign(id: string, host: string | null) {
    const vm = cloud!.vms.find((vm) => vm.id === id)!;
    const { interfaces, id: _, ...rest } = vm;
    const body = { ...rest, host, networks: interfaces.map((i) => i.network) };
    const { error } = await api.PUT("/api/v1/vms/{id}", { params: { path: { id } }, body });
    await load();
    if (error) problem = error.error;
    // The panel shows the machine as it is now.
    else version += 1;
    return !error;
  }

  let version = $state(0);

  /** Shows something; something new starts empty, even after another new one of the same kind. */
  function show(next: Selection) {
    if (next && !next.id) version += 1;
    selection = next;
  }

  async function logout() {
    await fetch("/auth/logout", { method: "POST", headers: csrf });
    location.reload();
  }

  $effect(() => {
    load();
    const timer = setInterval(() => document.hidden || load(), 5000);
    return () => clearInterval(timer);
  });
</script>

<svelte:window onkeydown={(event) => event.key === "Escape" && (selection = null)} />

<div class="app">
  <nav>
    <img src="/favicon.svg" alt="" width="24" height="24" />
    <h1>uflosc</h1>
    {#if operator}
      {#each kinds as { kind, label } (kind)}
        {#if kind !== "host" || cloud?.me.role === "admin"}
          <button onclick={() => show({ kind, id: null })}>+ {label}</button>
        {/if}
      {/each}
    {/if}
    <span class="space"></span>
    {#if problem && !access}<span class="error" role="alert">{problem}</span>{/if}
    {#if cloud?.me.login}
      <small>{cloud.me.name ?? "Signed in"} · {cloud.me.role}</small>
      <button onclick={logout}>Sign out</button>
    {/if}
  </nav>

  {#if cloud}
    <Canvas {cloud} {selection} editable={operator} select={show} {move} {assign} />
    {#if !cloud.networks.length && !cloud.vms.length && !cloud.hosts.length}
      <p class="hint">Nothing planned yet. Start with a network, then add machines.</p>
    {/if}
    <aside>
      {#if selection}
        {#key `${selection.kind} ${selection.id} ${version}`}
          {#if selection.kind === "rule"}
            <RulePanel {cloud} {selection} {done} close={() => (selection = null)} />
          {:else}
            <Panel {cloud} kind={selection.kind} id={selection.id} {done} select={show} close={() => (selection = null)} />
          {/if}
        {/key}
      {:else}
        <Overview {cloud} {done} select={show} />
      {/if}
    </aside>
  {:else if access === "login"}
    <main><a class="main" href="/auth/login">Sign in</a></main>
  {:else}
    <main><p>{problem || "Loading …"}</p></main>
  {/if}
</div>

<style>
  .app {
    display: grid;
    grid-template: auto 1fr / 1fr 22rem;
    height: 100dvh;
  }
  nav {
    grid-column: 1 / -1;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    padding: 0.6rem 1rem;
    border-bottom: 1px solid var(--border);
  }
  h1 {
    margin: 0 1rem 0 0;
    font-size: 1.1rem;
  }
  .space {
    flex: 1;
  }
  aside {
    overflow-y: auto;
    padding: 1rem;
    border-left: 1px solid var(--border);
    background: var(--surface);
  }
  main {
    grid-column: 1 / -1;
    place-self: center;
  }
  .hint {
    grid-area: 2 / 1;
    place-self: center;
    pointer-events: none;
    color: var(--muted-text);
  }
  @media (max-width: 800px) {
    .app {
      grid-template: auto 1fr 45dvh / 1fr;
    }
    aside {
      border-left: 0;
      border-top: 1px solid var(--border);
    }
  }
</style>
