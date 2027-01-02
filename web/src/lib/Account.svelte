<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Who is signed in, and what belongs to them rather than to the cloud. Without a login it is whoever sits at this computer. -->
<script lang="ts">
  import { tick } from "svelte";
  import type { Cloud } from "./api";
  import Icon from "./Icon.svelte";
  import ThemeSwitch from "./ThemeSwitch.svelte";

  let {
    me,
    version,
    settings,
    shortcuts,
    logout,
  }: {
    me: Cloud["me"];
    /** Of uflosc. */
    version: string;
    settings: () => void;
    shortcuts: () => void;
    logout: () => void;
  } = $props();

  // White on each is 5:1 and more, and each is 3:1 and more on the bar, light and dark.
  const COLOURS = ["#9a5b0c", "#b0434a", "#a8457e", "#8255b5", "#4d68b8", "#23768f", "#2c7d5b", "#5f7527"];

  const uid = $props.id();
  const name = $derived(me.login ? (me.name ?? "Signed in") : "This computer");
  const letters = $derived.by(() => {
    const words = (me.login && me.name ? me.name : "").split(/[\s@._-]+/u).filter((word) => /^[\p{L}\p{N}]/u.test(word));
    const ends = words.length > 1 ? [words[0]!, words.at(-1)!] : words;
    return ends.map((word) => [...word][0]!.toUpperCase()).join("");
  });
  const colour = $derived(COLOURS[[...(me.account ?? name)].reduce((sum, sign) => (sum * 31 + sign.codePointAt(0)!) >>> 0, 7) % COLOURS.length]);

  let open = $state(false);
  let root = $state<HTMLElement>();
  let button = $state<HTMLElement>();
  const items = () => [...(root?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])];

  async function show(last = false) {
    open = true;
    await tick();
    items().at(last ? -1 : 0)?.focus();
  }

  function hide(back = true) {
    open = false;
    if (back) button?.focus();
  }

  function run(act: () => void) {
    // First back to the button: what opens now leads back there when it closes.
    hide();
    act();
  }

  function key(event: KeyboardEvent) {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to: Record<string, number> = {
      ArrowDown: at + 1,
      ArrowRight: at + 1,
      ArrowUp: at - 1,
      ArrowLeft: at - 1,
      Home: 0,
      End: -1,
    };
    if (event.key === "Escape") {
      // Not also what is selected.
      event.stopPropagation();
      hide();
    } else if (event.key === "Tab") return hide();
    else if (event.key in to) all.at(to[event.key]! % all.length)?.focus();
    else return;
    event.preventDefault();
  }
</script>

{#snippet face()}
  {#if letters}<span class="face" style:background={colour} aria-hidden="true">{letters}</span>
  {:else}<span class="face nobody"><Icon sign={me.login ? "person" : "machines"} /></span>{/if}
{/snippet}

<svelte:window onpointerdown={(event) => open && !root?.contains(event.target as Node) && hide(false)} />

<div class="account" bind:this={root}>
  <button
    bind:this={button}
    class="who"
    aria-haspopup="menu"
    aria-expanded={open}
    aria-controls={open ? uid : undefined}
    aria-label="{name}: account and settings"
    title={name}
    onclick={() => (open ? hide() : show())}
    onkeydown={(event) => {
      if (open || !["ArrowDown", "ArrowUp"].includes(event.key)) return;
      event.preventDefault();
      show(event.key === "ArrowUp");
    }}
  >
    {@render face()}
  </button>

  {#if open}
    <div class="menu" id={uid} role="menu" tabindex="-1" aria-label={name} onkeydown={key}>
      <div class="me" role="presentation">
        {@render face()}
        <div>
          <strong>{name}</strong>
          {#if me.email && me.email !== name}<small>{me.email}</small>{/if}
          <small>{me.login ? me.role : "No login · admin"}</small>
        </div>
      </div>
      <div class="theme" role="presentation"><ThemeSwitch menu /></div>
      <button role="menuitem" tabindex="-1" onclick={() => run(settings)}><Icon sign="settings" />Settings</button>
      {#if me.account_url}
        <a role="menuitem" tabindex="-1" href={me.account_url} target="_blank" rel="noopener noreferrer" onclick={() => hide()}>
          <Icon sign="person" />Account and security<small><Icon sign="outside" /><span class="unseen">opens in a new tab</span></small>
        </a>
      {/if}
      <button role="menuitem" tabindex="-1" onclick={() => run(shortcuts)}><Icon sign="keys" />Keyboard shortcuts</button>
      <a role="menuitem" tabindex="-1" href="https://uflosc.dev/" target="_blank" rel="noopener noreferrer" onclick={() => hide()}>
        <Icon sign="book" />Documentation<small><Icon sign="outside" /><span class="unseen">opens in a new tab</span></small>
      </a>
      <a role="menuitem" tabindex="-1" href="/licenses.txt" target="_blank" rel="noopener" onclick={() => hide()}>
        <Icon sign="text" />Licences<small><Icon sign="outside" /><span class="unseen">opens in a new tab</span></small>
      </a>
      {#if me.login}
        <hr />
        <button role="menuitem" tabindex="-1" onclick={() => run(logout)}><Icon sign="leave" />Sign out</button>
      {/if}
      <small class="version" role="presentation">uflosc {version}</small>
    </div>
  {/if}
</div>

<style>
  .account {
    position: relative;
    flex: none;
  }
  .who {
    display: grid;
    place-items: center;
    width: 2.3rem;
    height: 2.3rem;
    padding: 0;
    border: 0;
    border-radius: 50%;
  }
  .who:hover:not(:disabled),
  .who[aria-expanded="true"] {
    background: var(--hover);
  }
  .face {
    display: grid;
    flex: none;
    place-items: center;
    width: 1.9rem;
    height: 1.9rem;
    border-radius: 50%;
    color: #fff;
    font-size: 0.85rem;
    font-weight: 600;
    line-height: 1;
  }
  .nobody {
    box-sizing: border-box;
    border: 1px solid var(--field);
    color: var(--muted-text);
  }
  .menu {
    position: absolute;
    z-index: 20;
    top: calc(100% + 0.3rem);
    right: 0;
    display: grid;
    box-sizing: border-box;
    width: min(17rem, calc(100vw - 1.2rem));
    max-height: calc(100dvh - 4rem);
    overflow-y: auto;
    padding: 0.35rem;
    border: 1px solid var(--field);
    border-radius: 6px;
    background: var(--surface);
    white-space: normal;
  }
  .me {
    display: flex;
    gap: 0.7rem;
    align-items: center;
    padding: 0.5rem 0.6rem 0.7rem;
  }
  .me div {
    display: grid;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .theme {
    display: flex;
    padding: 0 0.6rem 0.6rem;
    margin-bottom: 0.35rem;
    border-bottom: 1px solid var(--border);
  }
  [role="menuitem"] {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    box-sizing: border-box;
    min-height: 2.15rem;
    padding: 0 0.6rem;
    border: 0;
    border-radius: 3px;
    color: inherit;
    text-align: start;
    text-decoration: none;
  }
  [role="menuitem"]:is(:hover, :focus) {
    background: var(--hover);
  }
  [role="menuitem"]:focus-visible {
    outline-offset: -2px;
  }
  [role="menuitem"] > :global(.icon),
  [role="menuitem"] small {
    color: var(--muted-text);
  }
  [role="menuitem"] small {
    display: flex;
    margin-left: auto;
  }
  .version {
    padding: 0.45rem 0.6rem 0.3rem;
  }
  hr {
    width: 100%;
    margin: 0.35rem 0;
    border: 0;
    border-top: 1px solid var(--border);
  }
  @media (max-width: 900px) {
    [role="menuitem"] {
      min-height: 2.75rem;
    }
  }
</style>
