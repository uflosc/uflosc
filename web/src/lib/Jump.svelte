<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Goes to anything in the cloud, or does something, by a few letters of its name. -->
<script lang="ts">
  import { opens, type Cloud, type Kind, type Selection } from "./api";
  import { shown, toggle, type Bar } from "./frame.svelte";
  import { fuzzy } from "./fuzzy";
  import Icon, { type Sign } from "./Icon.svelte";
  import { inside } from "./messages";
  import { title } from "./rules";
  import { openConsole } from "./terminal/consoles.svelte";
  import { PAGES, type Page } from "./view.svelte";

  let {
    cloud,
    terminal,
    adds,
    select,
    open,
    close,
  }: {
    cloud: Cloud;
    /** Opens it. */
    terminal: () => void;
    /** What may be added. */
    adds: { kind: Kind; label: string }[];
    select: (selection: Selection) => void;
    open: (page: Page) => void;
    close: () => void;
  } = $props();

  type Entry = { name: string; what: string; sign: Sign; act: () => void };

  const go = (kind: Kind, id: string | null) => () => select({ kind, id });
  const BARS: [Bar, string][] = [["left", "left"], ["bottom", "bottom"], ["right", "right"]];
  const all = $derived<Entry[]>([
    ...PAGES.map(({ page, label }) => ({ name: label, what: "page", sign: page, act: () => open(page) })),
    ...cloud.hosts.map(({ id, name }) => ({ name, what: "host", sign: "hosts" as const, act: go("host", id) })),
    ...cloud.vms.map(({ id, name }) => ({ name, what: "machine", sign: "machines" as const, act: go("vm", id) })),
    ...cloud.vms.flatMap((vm) => vm.ways.map(({ name }) => ({ name, what: `web address of ${vm.name}`, sign: "domains" as const, act: go("way", name) }))),
    ...cloud.redirects.flatMap(({ id, names, target }) => names.map((name) => ({ name, what: `redirects to ${target}`, sign: "domains" as const, act: go("redirect", id) }))),
    ...cloud.zones.map(({ name }) => ({ name, what: "zone", sign: "domains" as const, act: go("zone", name) })),
    ...cloud.copies.map(({ zone }) => ({ name: zone, what: "zone managed elsewhere", sign: "domains" as const, act: go("zone", zone) })),
    ...cloud.dynamics.map(({ id, name }) => ({ name, what: "device that reports", sign: "domains" as const, act: go("dynamic", id) })),
    ...(cloud.updates ? [{ name: cloud.updates.name, what: "where devices report", sign: "domains" as const, act: go("reports", cloud.updates.name) }] : []),
    ...cloud.devices.map(({ id, name }) => ({ name, what: "device", sign: "devices" as const, act: go("device", id) })),
    ...(cloud.vpn ? [{ name: cloud.vpn.name, what: "the designer, for devices", sign: "devices" as const, act: go("vpn", cloud.vpn.name) }] : []),
    ...cloud.networks.map(({ id, name }) => ({ name, what: "network", sign: "networks" as const, act: go("network", id) })),
    ...cloud.rules.map((rule) => ({ name: title(cloud, rule), what: "rule", sign: "rule" as const, act: go("rule", rule.id) })),
    ...adds.map(({ kind, label }) => ({ name: `Add a ${inside(label)}`, what: "", sign: "plus" as const, act: go(kind, null) })),
    ...cloud.vms.filter(({ id }) => opens(cloud, id)).map(({ id, name }) => ({ name: `Console of ${name}`, what: "", sign: "terminal" as const, act: () => openConsole(id) })),
    { name: "Terminal", what: "Alt+Shift+4", sign: "terminal" as const, act: terminal },
    ...BARS.map(([bar, name], at) => ({
      name: `${shown(bar) ? "Hide" : "Show"} the ${name} bar`,
      what: `Alt+Shift+${at + 1}`,
      sign: bar,
      act: () => toggle(bar),
    })),
  ]);

  const uid = $props.id();
  let typed = $state("");
  let at = $state(0);
  const found = $derived.by(() => {
    if (!typed.trim()) return all.map((entry) => ({ ...entry, letters: [] as number[] }));
    return all
      .flatMap((entry) => {
        const fit = fuzzy(typed, entry.name);
        return fit ? [{ ...entry, letters: fit.at, score: fit.score }] : [];
      })
      .sort((a, b) => b.score - a.score)
      .slice(0, 50);
  });
  const marked = $derived(Math.min(at, found.length - 1));

  const modal = (node: HTMLDialogElement) => {
    const before = document.activeElement;
    node.showModal();
    return () => {
      node.close();
      if (document.activeElement === document.body && before instanceof HTMLElement && before.isConnected) before.focus();
    };
  };
  const inSight = (on: boolean) => (node: HTMLElement) => {
    if (on) node.scrollIntoView({ block: "nearest" });
  };

  function run(entry: Entry | undefined) {
    if (!entry) return;
    close();
    entry.act();
  }

  function key(event: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && found.length) at = (marked + step + found.length) % found.length;
    else if (event.key === "Enter") run(found[marked]);
    else return;
    event.preventDefault();
  }
</script>

<!-- A click beside it closes it; the keyboard has Escape. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  {@attach modal}
  aria-label="Find or do something"
  oncancel={(event) => (event.preventDefault(), close())}
  onkeydown={(event) => event.key === "Escape" && event.stopPropagation()}
  onclick={(event) => event.target === event.currentTarget && close()}
>
  <input
    role="combobox"
    aria-expanded="true"
    aria-controls="{uid}-found"
    aria-activedescendant={found.length ? `${uid}-${marked}` : undefined}
    aria-label="Find or do something"
    placeholder="A name, a page, or what to do"
    autocomplete="off"
    spellcheck="false"
    bind:value={typed}
    oninput={() => (at = 0)}
    onkeydown={key}
  />
  <div class="found" id="{uid}-found" role="listbox" aria-label="Found">
    {#each found as entry, nth (nth)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div id="{uid}-{nth}" role="option" tabindex="-1" aria-selected={nth === marked} onclick={() => run(entry)} {@attach inSight(nth === marked)}>
        <Icon sign={entry.sign} />
        <span>
          {#each entry.name as letter, place (place)}{#if entry.letters.includes(place)}<b>{letter}</b>{:else}{letter}{/if}{/each}
        </span>
        <small>{entry.what}</small>
      </div>
    {:else}
      <p>Nothing found.</p>
    {/each}
  </div>
</dialog>

<style>
  dialog {
    width: min(38rem, calc(100vw - 1.5rem));
    max-width: none;
    margin-top: 3.5rem;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--field);
    border-radius: 6px;
    background: var(--surface);
    color: var(--fg);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 45%);
  }
  input {
    width: 100%;
    height: 2.9rem;
    padding: 0 1rem;
    border: 0;
    border-bottom: 1px solid var(--border);
    border-radius: 0;
    font-size: 1.1rem;
  }
  input:focus-visible {
    outline: 0;
  }
  .found {
    max-height: min(26rem, 60vh);
    overflow-y: auto;
    padding: 0.3rem;
  }
  [role="option"] {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    min-height: 2.1rem;
    padding: 0 0.7rem;
    border-radius: 3px;
    cursor: pointer;
  }
  [role="option"]:hover {
    background: var(--hover);
  }
  [aria-selected="true"],
  [aria-selected="true"]:hover {
    background: var(--tint);
    box-shadow: inset 2px 0 var(--accent);
  }
  [role="option"] > :global(.icon) {
    color: var(--muted-text);
  }
  span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  b {
    color: var(--accent);
  }
  p {
    padding: 0.6rem 0.7rem;
    color: var(--muted-text);
  }
</style>
