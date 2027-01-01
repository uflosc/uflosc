<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan of the cloud in the middle, drawn or as lists, what is selected beside it. -->
<script lang="ts">
  import { api, csrf, type Cloud, type Kind, type Picture, type Selection } from "./lib/api";
  import Canvas from "./lib/Canvas.svelte";
  import Compare from "./lib/Compare.svelte";
  import { leave, unsaved } from "./lib/drafts.svelte";
  import Leave from "./lib/Leave.svelte";
  import Lists from "./lib/Lists.svelte";
  import type { Point } from "./lib/layout";
  import MachineForm from "./lib/MachineForm.svelte";
  import Overview from "./lib/Overview.svelte";
  import Panel from "./lib/Panel.svelte";
  import RulePanel from "./lib/RulePanel.svelte";
  import Since from "./lib/Since.svelte";
  import ThemeSwitch from "./lib/ThemeSwitch.svelte";
  import { view } from "./lib/view.svelte";
  import ViewSwitch from "./lib/ViewSwitch.svelte";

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
    // Something somebody else removed is not selected any more – unless that would lose what is typed.
    const all = drawn ? [...drawn.networks, ...drawn.vms, ...drawn.hosts, ...drawn.rules] : [];
    if (selection?.id && !all.some((thing) => thing.id === selection?.id)) {
      if (unsaved()) problem = "Somebody removed what you are changing.";
      else selection = null;
    }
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
    if (!(await leave())) return false;
    const vm = cloud!.vms.find((vm) => vm.id === id)!;
    const { interfaces, id: _, ...rest } = vm;
    const body = { ...rest, host, networks: interfaces.map((i) => i.network) };
    const { error } = await api.PUT("/api/v1/vms/{id}", { params: { path: { id } }, body });
    await load();
    if (error) problem = error.error;
    return !error;
  }

  // A text to compare the plan with: what it would do is drawn, nothing is changed by looking.
  let text = $state.raw<File | null>(null);
  // Or what was changed since one was applied.
  let since = $state(false);
  let picture = $state.raw<Picture | null>(null);
  const comparing = $derived(!!text || since);
  // What a text would do is drawn, never listed.
  const listed = $derived(view() === "list" && !comparing && !!cloud);
  let over = $state(false);
  let input = $state<HTMLInputElement>();
  const drawn = $derived.by((): Cloud | null => {
    if (!cloud || !picture) return cloud;
    const { networks, vms, rules } = picture;
    // Machines are as they are now; and a host may be gone since the preview.
    const as = (vm: Cloud["vms"][number]) => ({
      ...vm,
      power: cloud!.vms.find(({ id }) => id === vm.id)?.power ?? null,
      host: cloud!.hosts.some(({ id }) => id === vm.host) ? vm.host : null,
    });
    return { ...cloud, networks, vms: vms.map(as), rules };
  });

  async function open(files?: FileList | null) {
    const [file] = files ?? [];
    if (!files || !file) return;
    if (files.length > 1) problem = "One text at a time: it says all of the cloud.";
    else if (await leave()) [text, since, picture, selection, problem] = [file, false, null, null, ""];
  }

  function close() {
    [text, since, picture, selection] = [null, false, null, null];
  }

  const withFile = (event: DragEvent) => !!event.dataTransfer?.types.includes("Files");

  function dragging(event: DragEvent) {
    if (!withFile(event)) return;
    event.preventDefault();
    over = !!cloud;
  }

  function dropped(event: DragEvent) {
    if (!withFile(event)) return;
    // Never opens the file in place of the designer.
    event.preventDefault();
    over = false;
    if (cloud) open(event.dataTransfer?.files);
  }

  async function download() {
    try {
      const { data, response } = await api.GET("/api/v1/description", { headers: { accept: "application/toml" }, parseAs: "blob" });
      if (!data) throw new Error(`${response.status}`);
      const link = document.createElement("a");
      link.href = URL.createObjectURL(data);
      link.download = "cloud.toml";
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
    } catch {
      problem = "The text could not be downloaded.";
    }
  }

  let version = $state(0);

  /** Shows something, at once or once it is clear what becomes of what is typed; says whether it was at once. */
  function show(next: Selection) {
    if (next?.id && next.id === selection?.id) return true;
    if (!unsaved()) return turn(next);
    void leave().then((go) => go && turn(next));
    return false;
  }

  function escape(event: KeyboardEvent) {
    if (event.key !== "Escape" || !selection) return;
    // Else the same key would close the question it opens.
    event.preventDefault();
    show(null);
  }

  /** Something new starts empty, even after another new one of the same kind. */
  function turn(next: Selection) {
    if (next && !next.id) version += 1;
    selection = next;
    return true;
  }

  async function logout() {
    if (!(await leave())) return;
    await fetch("/auth/logout", { method: "POST", headers: csrf });
    location.reload();
  }

  $effect(() => {
    load();
    const timer = setInterval(() => document.hidden || load(), 5000);
    return () => clearInterval(timer);
  });
</script>

<svelte:window
  onkeydown={escape}
  ondragover={dragging}
  ondragleave={(event) => event.relatedTarget || (over = false)}
  ondrop={dropped}
/>

<div class="app" class:listed>
  <nav>
    <img src="/favicon.svg" alt="" width="24" height="24" />
    <h1>uflosc</h1>
    {#if cloud && !comparing}<ViewSwitch />{/if}
    {#if operator && !comparing && !listed}
      {#each kinds as { kind, label } (kind)}
        {#if kind !== "host" || cloud?.me.role === "admin"}
          <button onclick={() => show({ kind, id: null })}>+ {label}</button>
        {/if}
      {/each}
    {/if}
    <span class="space"></span>
    {#if problem && !access}<span class="error" role="alert">{problem}</span>{/if}
    {#if cloud}
      <button onclick={download} title="The plan as a text to keep">Download as text</button>
      <button onclick={() => input?.click()} title="Shows what a text would change – or drop the file anywhere here">Compare with a text</button>
      <input
        bind:this={input}
        type="file"
        accept=".toml,.json"
        hidden
        onchange={(event) => (open(event.currentTarget.files), (event.currentTarget.value = ""))}
      />
    {/if}
    <ThemeSwitch />
    {#if cloud?.me.login}
      <small>{cloud.me.name ?? "Signed in"} · {cloud.me.role}</small>
      <button onclick={logout}>Sign out</button>
    {/if}
  </nav>

  {#if cloud && drawn}
    {#if listed}
      <Lists {cloud} {selection} select={show} />
    {:else}
      <Canvas cloud={drawn} {selection} editable={operator && !comparing} happens={picture?.happens} select={show} {move} {assign} />
    {/if}
    {#if over}<p class="drop">Drop the text to see what it would change</p>{/if}
    {#if !listed && !comparing && !cloud.networks.length && !cloud.vms.length && !cloud.hosts.length}
      <p class="hint">Nothing planned yet. Start with a network, then add machines.</p>
    {/if}
    <aside class:form={selection && !comparing}>
      {#if text}
        {#key text}
          <Compare {cloud} {text} {operator} bind:picture {done} select={(next) => (selection = next)} {close} />
        {/key}
      {:else if since}
        <Since {cloud} bind:picture {download} select={(next) => (selection = next)} {close} />
      {:else if selection}
        {#key `${selection.kind} ${selection.id} ${version}`}
          {#if selection.kind === "rule"}
            <RulePanel {cloud} {selection} {done} close={() => show(null)} />
          {:else if selection.kind === "vm"}
            <MachineForm {cloud} id={selection.id} {done} select={show} close={() => show(null)} />
          {:else}
            <Panel {cloud} kind={selection.kind} id={selection.id} {done} select={show} close={() => show(null)} />
          {/if}
        {/key}
      {:else}
        <Overview {cloud} {done} select={show} compare={() => (since = true)} />
      {/if}
    </aside>
  {:else if access === "login"}
    <main><a class="main" href="/auth/login">Sign in</a></main>
  {:else}
    <main><p>{problem || "Loading …"}</p></main>
  {/if}
</div>
<Leave />

<style>
  .app {
    display: grid;
    grid-template: auto 1fr / 1fr 24rem;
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
  /* Each has its place, so that a hint over the canvas does not push it aside. */
  .app > :global(:is(.canvas, .lists)) {
    grid-area: 2 / 1;
  }
  aside {
    grid-area: 2 / 2;
    display: flex;
    flex-direction: column;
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
  .drop {
    grid-area: 2 / 1;
    z-index: 3;
    display: grid;
    place-items: center;
    margin: 1rem;
    border: 2px dashed var(--accent);
    border-radius: 6px;
    background: color-mix(in srgb, var(--surface) 85%, transparent);
    font-size: 1.05rem;
    pointer-events: none;
  }
  @media (max-width: 800px) {
    .app {
      grid-template: auto 1fr 45dvh / 1fr;
    }
    aside {
      grid-area: 3 / 1;
      border-left: 0;
      border-top: 1px solid var(--border);
    }
    /* A form needs the room; closing it leads back. */
    .form {
      grid-area: 2 / 1 / 4;
      z-index: 2;
    }
    /* A list is as long as it is, and the overview follows it. */
    .listed {
      grid-template: auto auto 1fr / 1fr;
      height: auto;
      min-height: 100dvh;
    }
    .listed .form {
      position: fixed;
      inset: 0;
      border-top: 0;
    }
  }
</style>
