<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan of the cloud in the middle, drawn or as lists; around it three bars somebody may hide: where to go, what is selected, what
     happens. -->
<script lang="ts">
  import { tick } from "svelte";
  import Account from "./lib/Account.svelte";
  import { api, csrf, type Cloud, type Drawn, type Kind, type Picture, type Selection } from "./lib/api";
  import Bars from "./lib/Bars.svelte";
  import Bottom from "./lib/Bottom.svelte";
  import Canvas from "./lib/Canvas.svelte";
  import Compare from "./lib/Compare.svelte";
  import { open as openEarlier } from "./lib/terminal/earlier.svelte";
  import { asks, endAll } from "./lib/terminal/sessions.svelte";
  import DynamicForm from "./lib/DynamicForm.svelte";
  import DynamicPanel from "./lib/DynamicPanel.svelte";
  import { leave, leaveConsoles, unask, unsaved } from "./lib/drafts.svelte";
  import { barred, bring, consoles, inFront, talking } from "./lib/terminal/consoles.svelte";
  import { narrow, rail, setTab, show as showBar, shown, size, tab, toggle, uncover, type Bar } from "./lib/frame.svelte";
  import DevicePanel from "./lib/DevicePanel.svelte";
  import Devices from "./lib/Devices.svelte";
  import Domains from "./lib/Domains.svelte";
  import Grip from "./lib/Grip.svelte";
  import History from "./lib/History.svelte";
  import HostForm from "./lib/HostForm.svelte";
  import Icon from "./lib/Icon.svelte";
  import Jump from "./lib/Jump.svelte";
  import { isSetUp, toSetUp } from "./lib/enrolled.svelte";
  import { entered, toEnter } from "./lib/handed.svelte";
  import Leave from "./lib/Leave.svelte";
  import Lists from "./lib/Lists.svelte";
  import type { Point } from "./lib/layout";
  import MachineForm from "./lib/MachineForm.svelte";
  import { inside, messages, sentence } from "./lib/messages";
  import Nav from "./lib/Nav.svelte";
  import Overview from "./lib/Overview.svelte";
  import NetworkForm from "./lib/NetworkForm.svelte";
  import People from "./lib/People.svelte";
  import RedirectPanel from "./lib/RedirectPanel.svelte";
  import ReportsPanel from "./lib/ReportsPanel.svelte";
  import RulePanel from "./lib/RulePanel.svelte";
  import Secrets from "./lib/Secrets.svelte";
  import Setup from "./lib/Setup.svelte";
  import Settings from "./lib/Settings.svelte";
  import { JUMP } from "./lib/shortcuts";
  import Shortcuts from "./lib/Shortcuts.svelte";
  import Since from "./lib/Since.svelte";
  import Status from "./lib/Status.svelte";
  import Tree from "./lib/Tree.svelte";
  import { OWN, PAGES, page, pageOf, setPage, view, type Page } from "./lib/view.svelte";
  import ViewSwitch from "./lib/ViewSwitch.svelte";
  import VpnPanel from "./lib/VpnPanel.svelte";
  import WayPanel from "./lib/WayPanel.svelte";
  import ZonePanel from "./lib/ZonePanel.svelte";
  import { zoneNames } from "./lib/zones";

  type Role = Cloud["me"]["role"];
  /** Each may do what those before it may. */
  const RANK: Role[] = ["viewer", "operator", "admin"];

  let cloud = $state.raw<Cloud | null>(null);
  let selection = $state<Selection>(null);
  let access = $state<"" | "login" | "refused">("");
  let problem = $state("");
  let asked = 0;
  // What is told whose role was taken away, and whether something typed went with it.
  let less = $state("");
  let lost = $state(false);
  let ended = $state("");

  const operator = $derived(cloud?.me.role === "operator" || cloud?.me.role === "admin");
  const kinds: { kind: Kind; label: string }[] = [
    { kind: "network", label: "Network" },
    { kind: "vm", label: "Machine" },
    { kind: "rule", label: "Rule" },
    { kind: "host", label: "Host" },
    { kind: "zone", label: "Zone" },
    { kind: "redirect", label: "Redirect" },
    { kind: "dynamic", label: "DynDNS name" },
    { kind: "device", label: "Device" },
  ];
  const adds = $derived(
    operator ? kinds.filter(({ kind }) => (!["host", "zone", "dynamic", "device"].includes(kind) || cloud?.me.role === "admin") && (kind !== "device" || cloud?.vpn)) : [],
  );
  const told = $derived(cloud ? messages(cloud) : []);
  let version = $state(0);
  let search = $state("");
  let jumping = $state(false);
  let dialog = $state<"" | "settings" | "shortcuts">("");

  async function load() {
    const mine = ++asked;
    try {
      const { data, error, response } = await api.GET("/api/v1/cloud");
      // An older answer never replaces a newer one.
      if (mine !== asked) return;
      access = response.status === 401 ? "login" : response.status === 403 ? "refused" : "";
      problem = data ? "" : ((error as { error?: string } | undefined)?.error ?? "");
      if (data) {
        const [before, now] = [cloud?.me, data.me];
        if (before && before.account !== now.account) {
          // Somebody else signed in, in another window of this browser.
          endAll();
          [less, lost] = ["", false];
        } else if (before && RANK.indexOf(now.role) < RANK.indexOf(before.role)) demoted(before.role, now.role);
        else if (before && before.role !== now.role) less = "";
        openEarlier(now.account ?? "");
        cloud = data;
      } else if (access) {
        // Whoever was in here is told why they are not any more.
        if (cloud && access === "login") {
          const shut = consoles().filter((one) => one.barred || one.state === "open");
          const names = shut.map(({ vm }) => cloud?.vms.find(({ id }) => id === vm)?.name ?? "a machine");
          ended = `Your sign-in has ended${names.length ? `, and with it the console of ${names.join(", ")}` : ""}.`;
        }
        [cloud, less] = [null, ""];
        endAll();
      }
    } catch {
      if (mine === asked) problem = "The server cannot be reached.";
    }
    // Something somebody else removed is not selected any more – unless that would lose what is typed.
    const named = {
      zone: cloud && zoneNames(cloud),
      way: cloud?.ways.map(({ name }) => name),
      redirect: cloud?.redirects.map(({ id }) => id),
      dynamic: cloud?.dynamics.map(({ id }) => id),
      device: cloud?.devices.map(({ id }) => id),
      vpn: cloud?.vpn ? [cloud.vpn.name] : [],
      reports: cloud?.updates ? [cloud.updates.name] : [],
    }[selection?.kind as string];
    const all = drawn ? [...drawn.networks, ...drawn.vms, ...drawn.hosts, ...drawn.rules] : [];
    const here = named ? named.some((name) => name === selection?.id) : all.some(({ id }) => id === selection?.id);
    if (selection?.id && !here) {
      if (unsaved()) problem = "Somebody removed what you are changing.";
      else selection = null;
    }
  }

  /** What somebody may no longer change is not open to be changed any more. */
  function demoted(from: Role, to: Role) {
    less = `You are ${to} here now, no longer ${from}.`;
    const kind = selection?.kind;
    if (!kind || (to === "operator" && ["network", "vm", "rule", "redirect"].includes(kind))) return;
    lost = unsaved();
    unask();
    if (!selection?.id) selection = null;
    version += 1;
  }

  async function done(created?: string) {
    await load();
    const kind = cloud?.vms.some((vm) => vm.id === created) ? "vm" : selection?.kind;
    if (created && kind) selection = { kind, id: created };
  }

  /** Whether it is fine to lead away from what is typed. Whoever goes on with it, or saves something wrong, has it in sight. */
  function away() {
    if (unsaved()) showBar("right");
    return leave();
  }

  async function move(places: ({ id: string } & Point)[]) {
    const all = places.map(({ id, x, y }) => api.PUT("/api/v1/places/{id}", { params: { path: { id } }, body: { x, y } }));
    const refused = (await Promise.all(all)).find(({ error }) => error)?.error;
    await load();
    if (refused) problem = refused.error;
  }

  async function assign(id: string, host: string | null) {
    if (!(await away())) return false;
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
  const here = $derived(PAGES.find((one) => one.page === page())!);
  // What a text would do is drawn, whatever page is open.
  const middle = $derived(comparing ? "designer" : OWN.includes(page()) ? page() : view());
  // The designer draws the plan only, no domains and no devices.
  const offers = (kind: Kind) => (middle === "designer" ? !OWN.includes(pageOf(kind)) : here.kinds.includes(kind));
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
    else if (await away()) [text, since, picture, selection, problem] = [file, false, null, null, ""];
    if (text) showBar("right");
  }

  function close() {
    [text, since, picture, selection] = [null, false, null, null];
    if (narrow()) uncover();
  }

  async function compare() {
    if (!(await away())) return;
    [since, selection] = [true, null];
    showBar("right");
  }

  const withFile = (event: DragEvent) => !!event.dataTransfer?.types.includes("Files");

  function dragging(event: DragEvent) {
    if (!withFile(event)) return;
    // The terminal takes texts for itself.
    over = !!cloud && !event.defaultPrevented;
    event.preventDefault();
  }

  function dropped(event: DragEvent) {
    if (!withFile(event)) return;
    over = false;
    if (event.defaultPrevented) return;
    // Never opens the file in place of the designer.
    event.preventDefault();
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

  /** Selects something, at once or once it is clear what becomes of what is typed; says whether it was at once. */
  function show(next: Selection, open = false) {
    if (next?.id && next.id === selection?.id && next.kind === selection.kind) return turn(next, open);
    if (!unsaved()) return turn(next, open);
    void away().then((go) => go && turn(next, open));
    return false;
  }

  function turn(next: Selection, open: boolean) {
    // Something new starts empty, even after another new one of the same kind.
    if (next && !next.id) version += 1;
    selection = next;
    // A comparison stays drawn: it is about the plan, which says nothing of domains and devices. The history stays where one was in it.
    if (next && middle !== "history" && (middle !== "designer" || (OWN.includes(pageOf(next.kind)) && !comparing))) setPage(pageOf(next.kind));
    if (next && (open || !next.id)) showBar("right");
    if (!next && narrow()) uncover();
    return true;
  }

  /** A page is also the way out of a comparison. What is selected stays, and what is typed. */
  function openPage(next: Page) {
    if (comparing) close();
    uncover();
    setPage(next);
  }

  const go = (next: Selection) => void show(next, true);

  /** Opens it with the cursor in it; open already, it closes, as the bars do. */
  function terminal(only = false) {
    if (!only && shown("bottom") && tab() === "terminal") return toggle("bottom");
    setTab("terminal");
    showBar("bottom");
    asks.what = "focus";
  }

  function keys(event: KeyboardEvent) {
    const { altKey, shiftKey, ctrlKey, metaKey } = event;
    if (altKey && shiftKey && !ctrlKey && !metaKey) {
      // The place of the key counts: with Shift, its sign is another one on every keyboard.
      if (event.code === "Digit4" && cloud) return event.preventDefault(), terminal();
      const bar = ({ Digit1: "left", Digit2: "bottom", Digit3: "right" } as Record<string, Bar>)[event.code];
      if (!bar || !cloud) return;
      event.preventDefault();
      toggle(bar);
    } else if ((ctrlKey || metaKey) && !altKey && !shiftKey && event.key.toLowerCase() === "k") {
      if (!cloud) return;
      event.preventDefault();
      if (!document.querySelector("dialog[open]")) jumping = true;
    } else if (event.key === "Escape" && !event.defaultPrevented) {
      // The bar that lies over the middle goes first, then what is selected.
      if (shown("right") || !uncover()) {
        if (!selection) return void uncover();
        // Else the same key would close the question it opens.
        event.preventDefault();
        show(null);
      }
    }
  }

  // Back to where one was. Read when the page is there, and the page does not change before the login.
  const signIn = $derived(access === "login" ? `/auth/login?next=${encodeURIComponent(location.pathname + location.search + location.hash)}` : "/auth/login");

  async function logout() {
    if (!(await away())) return;
    const typed = talking();
    const names = typed.map(({ vm }) => cloud?.vms.find(({ id }) => id === vm)?.name ?? "a machine");
    if (names.length && !(await leaveConsoles(names))) {
      // The question gives the keys back to where they were; they belong into the console.
      await tick();
      return bring(typed.find((one) => one === inFront()) ?? typed[0]!);
    }
    const answer = await fetch("/auth/logout", { method: "POST", headers: csrf }).catch(() => null);
    if (!answer?.ok) return void (problem = "Signing out did not work: you are still signed in.");
    endAll();
    // The provider keeps a login of its own: without ending that, the next one at this computer is let in without a password.
    const { next } = (await answer.json().catch(() => ({}))) as { next?: string | null };
    if (next) location.assign(next);
    else location.reload();
  }

  $effect(() => {
    load();
    const timer = setInterval(() => document.hidden || load(), 5000);
    return () => clearInterval(timer);
  });
  // Whoever lost a console with the role or the login lost more than that.
  $effect(() => void (barred() && load()));
</script>

<svelte:window
  onkeydown={keys}
  ondragover={dragging}
  ondragleave={(event) => event.relatedTarget || (over = false)}
  ondrop={dropped}
/>

<div
  class="app"
  style:--left={cloud && shown("left") && !narrow() ? `${size("left")}px` : "0px"}
  style:--right={cloud && shown("right") && !narrow() ? `${size("right")}px` : "0px"}
  style:--bottom={cloud && shown("bottom") && !narrow() ? `min(${size("bottom")}px, 100dvh - 14rem)` : "0px"}
>
  <header>
    <img src="/favicon.svg" alt="" width="20" height="20" />
    <strong>uflosc</strong>
    {#if cloud}
      <button class="jump" onclick={() => (jumping = true)} aria-keyshortcuts="Control+K Meta+K" aria-label="Find or do something">
        <Icon sign="search" /><span>Find or do something</span><kbd>{JUMP}</kbd>
      </button>
    {:else}<span class="space"></span>{/if}
    {#if cloud}
      <Bars />
      <Account me={cloud.me} version={cloud.version} settings={() => (dialog = "settings")} shortcuts={() => (dialog = "shortcuts")} {logout} />
    {/if}
  </header>

  {#if cloud && drawn}
    <div class="bar left" class:over={narrow()} hidden={!shown("left")}>
      <Nav {cloud} open={openPage} />
      {#if !rail()}
        <div class="find">
          <input
            type="search"
            bind:value={search}
            placeholder="Find in the cloud"
            aria-label="Find in the cloud"
            onkeydown={(event) => event.key === "Escape" && search && (event.stopPropagation(), (search = ""))}
          />
        </div>
        <Tree cloud={drawn} {selection} {search} select={go} />
      {/if}
      {#if !narrow()}<Grip bar="left" label="Width of the left bar" />{/if}
    </div>

    <main>
      {#if problem}<p class="error problem" role="alert">{problem}</p>{/if}
      {#if less}
        <div class="less" role="alert">
          <p>{less}{lost ? " What you typed was not saved and is gone." : ""}</p>
          <button onclick={() => ([less, lost] = ["", false])}>OK</button>
        </div>
      {/if}
      <div class="head">
        <h1>{comparing ? "Comparison" : here.label}</h1>
        {#if !comparing}
          {#if !OWN.includes(page())}<ViewSwitch />{/if}
          <span class="space"></span>
          {#each adds as { kind, label } (kind)}
            {#if offers(kind)}
              <button onclick={() => show({ kind, id: null })} aria-label="Add a {inside(label)}">+ {label}</button>
            {/if}
          {/each}
        {/if}
      </div>
      <div class="page">
        {#if middle === "overview"}
          <Overview {cloud} messages={told} {done} select={go} {compare} {download} upload={() => input?.click()} />
        {:else if middle === "domains"}
          <Domains {cloud} {selection} select={(next, open) => show(next, open || narrow())} />
        {:else if middle === "devices"}
          <Devices {cloud} {selection} select={(next, open) => show(next, open || narrow())} />
        {:else if middle === "access"}
          <People {cloud} {done} />
        {:else if middle === "history"}
          <History {cloud} select={go} />
        {:else if middle === "list"}
          <Lists {cloud} kinds={here.kinds as Drawn[]} {selection} select={(next, open) => show(next, open || narrow())} />
        {:else}
          <Canvas
            cloud={drawn}
            {selection}
            editable={operator && !comparing}
            happens={picture?.happens}
            select={show}
            open={go}
            {move}
            {assign}
          />
          {#if !comparing && !cloud.networks.length && !cloud.vms.length && !cloud.hosts.length}
            <p class="hint">Nothing planned yet. Start with a network, then add machines.</p>
          {/if}
        {/if}
        {#if over}<p class="drop">Drop the text to see what it would change</p>{/if}
      </div>
    </main>

    <!-- Hidden, not gone: what is typed in it stays. -->
    <aside class="bar right" class:over={narrow()} aria-label="Properties" hidden={!shown("right")}>
      <div class="content">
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
              <MachineForm {cloud} id={selection.id} {done} select={go} close={() => show(null)} />
            {:else if selection.kind === "zone"}
              <ZonePanel {cloud} name={selection.id} {done} select={go} close={() => show(null)} />
            {:else if selection.kind === "redirect"}
              <RedirectPanel {cloud} id={selection.id} {done} select={go} close={() => show(null)} />
            {:else if selection.kind === "way"}
              <WayPanel {cloud} name={selection.id!} {done} select={go} close={() => show(null)} />
            {:else if selection.kind === "dynamic"}
              {#if selection.id}
                <DynamicPanel {cloud} id={selection.id} {done} select={go} close={() => show(null)} />
              {:else}
                <DynamicForm {cloud} {done} close={() => show(null)} />
              {/if}
            {:else if selection.kind === "device"}
              <DevicePanel {cloud} id={selection.id} {done} select={go} close={() => show(null)} />
            {:else if selection.kind === "vpn"}
              <VpnPanel {cloud} {done} close={() => show(null)} />
            {:else if selection.kind === "reports"}
              <ReportsPanel {cloud} {done} select={go} close={() => show(null)} />
            {:else if selection.kind === "network"}
              <NetworkForm {cloud} id={selection.id} {done} select={go} close={() => show(null)} />
            {:else}
              <HostForm {cloud} id={selection.id} {done} select={go} close={() => show(null)} />
            {/if}
          {/key}
        {:else}
          <p class="nothing">Nothing is selected. What you select shows its properties here.</p>
        {/if}
      </div>
      {#if !narrow()}<Grip bar="right" label="Width of the right bar" />{/if}
    </aside>

    <section class="bar bottom" class:over={narrow()} aria-label="Terminal, messages, events and changes" hidden={!shown("bottom")}>
      <Bottom {cloud} messages={told} select={go} {compare} {download} {done} />
      {#if !narrow()}<Grip bar="bottom" label="Height of the bottom bar" />{/if}
    </section>

    {#if narrow() && (shown("left") || shown("right") || shown("bottom"))}
      <!-- For the pointer; the keyboard has Escape. -->
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="behind" onclick={uncover}></div>
    {/if}
    <div class="status"><Status {cloud} messages={told} /></div>
    <input
      bind:this={input}
      type="file"
      accept=".toml,.json"
      hidden
      onchange={(event) => (open(event.currentTarget.files), (event.currentTarget.value = ""))}
    />
  {:else}
    <div class="alone">
      {#if access === "login" && ended}<p role="alert">{ended}</p>{/if}
      {#if access === "login"}<a class="main" href={signIn}>Sign in</a>{:else}<p>{problem ? sentence(problem) : "Loading …"}</p>{/if}
      {#if access === "refused"}
        <p><small>Whoever manages the login gives you one: viewer, operator or admin.</small></p>
        <button onclick={logout}>Sign out</button>
      {/if}
    </div>
  {/if}
</div>
{#if jumping && cloud}<Jump {cloud} terminal={() => terminal(true)} adds={comparing ? [] : adds} select={go} open={openPage} close={() => (jumping = false)} />{/if}
{#if toEnter()}
  {#key toEnter()}<Secrets {...toEnter()!} close={entered} />{/key}
{/if}
{#if toSetUp()}<Setup {...toSetUp()!} close={isSetUp} />{/if}
{#if dialog === "settings"}<Settings close={() => (dialog = "")} />{/if}
{#if dialog === "shortcuts"}<Shortcuts close={() => (dialog = "")} />{/if}
<Leave />

<style>
  .app {
    display: grid;
    grid-template:
      "top top top" 2.9rem
      "left main right" minmax(0, 1fr)
      "left bottom right" var(--bottom)
      "status status status" 1.9rem
      / var(--left) minmax(0, 1fr) var(--right);
    height: 100dvh;
    overflow: hidden;
  }
  header {
    grid-area: top;
    display: flex;
    gap: 0.6rem;
    align-items: center;
    padding: 0 0.6rem 0 0.9rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    white-space: nowrap;
  }
  header strong {
    font-size: 1.1rem;
  }
  .jump {
    display: flex;
    flex: 0 1 26rem;
    gap: 0.5rem;
    align-items: center;
    min-width: 0;
    margin: 0 auto;
    overflow: hidden;
    background: var(--bg);
    color: var(--muted-text);
  }
  .jump span {
    flex: 1;
    overflow: hidden;
    text-align: start;
    text-overflow: ellipsis;
  }
  kbd {
    font: inherit;
    font-size: 0.85rem;
  }
  .space {
    flex: 1;
  }
  .bar {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--surface);
  }
  .bar[hidden] {
    display: none;
  }
  .left {
    grid-area: left;
    border-right: 1px solid var(--border);
  }
  .right {
    grid-area: right;
    border-left: 1px solid var(--border);
  }
  .bottom {
    grid-area: bottom;
    border-top: 1px solid var(--border);
    background: var(--bg);
  }
  .content {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
    padding: 1rem;
  }
  .nothing {
    color: var(--muted-text);
  }
  .find {
    display: flex;
    flex: none;
    gap: 0.3rem;
    align-items: center;
    padding: 0.45rem 0.6rem 0.35rem;
    border-top: 1px solid var(--border);
  }
  .find input {
    flex: 1;
    min-width: 0;
    background: var(--bg);
  }
  main {
    grid-area: main;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .head {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: 0.4rem 0.6rem;
    align-items: center;
    min-height: 3.2rem;
    padding: 0.35rem 0.9rem;
    box-sizing: border-box;
    border-bottom: 1px solid var(--border);
  }
  h1 {
    margin: 0 0.4rem 0 0;
    font-size: 1.05rem;
  }
  .problem {
    flex: none;
    padding: 0.5rem 0.9rem;
    border-bottom: 1px solid var(--border);
    box-shadow: inset 3px 0 var(--bad);
  }
  .less {
    display: flex;
    flex: none;
    gap: 0.6rem;
    align-items: center;
    padding: 0.35rem 0.9rem;
    border-bottom: 1px solid var(--border);
    background: var(--tint);
  }
  .less p {
    flex: 1;
    margin: 0;
  }
  /* What is in it lies on one place, so that a hint over the canvas does not push it aside. */
  .page {
    display: grid;
    flex: 1;
    min-height: 0;
  }
  .page > :global(*) {
    grid-area: 1 / 1;
    min-width: 0;
    min-height: 0;
  }
  .status {
    grid-area: status;
    display: grid;
    min-width: 0;
  }
  .alone {
    grid-row: 2 / -1;
    grid-column: 1 / -1;
    place-self: center;
    padding: 1rem;
    text-align: center;
  }
  .alone .main {
    display: inline-block;
    margin-top: 0.8rem;
  }
  .page > .hint {
    place-self: center;
    padding: 1rem;
    color: var(--muted-text);
    pointer-events: none;
  }
  .page > .drop {
    z-index: 3;
    display: grid;
    place-items: center;
    margin: 1rem;
    border: 2px dashed var(--accent);
    border-radius: 6px;
    background: color-mix(in srgb, var(--bg) 85%, transparent);
    font-size: 1.15rem;
    pointer-events: none;
  }
  /* Where there is little room, a bar lies over the middle. */
  .over {
    position: fixed;
    z-index: 11;
    inset: 2.9rem 0 1.9rem;
  }
  .over.left {
    right: auto;
    width: min(19rem, 86vw);
  }
  .over.right {
    left: auto;
    width: min(27rem, 100vw);
  }
  .over.bottom {
    top: auto;
    height: min(62dvh, 30rem);
  }
  .behind {
    position: fixed;
    z-index: 10;
    inset: 2.9rem 0 1.9rem;
    background: rgb(0 0 0 / 45%);
  }
  @media (max-width: 900px) {
    .jump :is(span, kbd) {
      display: none;
    }
    .head .space {
      flex-basis: 100%;
    }
    .jump {
      flex: none;
      margin-right: 0;
      border: 0;
      background: none;
    }
  }
</style>
