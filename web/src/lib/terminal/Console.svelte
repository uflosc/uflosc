<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The console of a machine: its serial line, as if one sat in front of it. -->
<script lang="ts">
  import { untrack } from "svelte";
  import type { Cloud, Selection } from "../api";
  import Icon from "../Icon.svelte";
  import { theme } from "../theme.svelte";
  import { passes, type Console } from "./consoles.svelte";

  let { cloud, it, select }: { cloud: Cloud; it: Console; select: (selection: Selection) => void } = $props();

  const vm = $derived(cloud.vms.find(({ id }) => id === it.vm));
  const name = $derived(vm?.name ?? "A machine that was removed");
  const host = $derived(cloud.hosts.find(({ id }) => id === vm?.host)?.name);
  const STATES = { opening: ["working", "connecting"], open: ["online", "connected"], closed: ["", "not connected"] } as const;

  // What it is drawn in belongs to the console: it moves in here while it is in front.
  const drawn = (node: HTMLElement) => {
    const one = it;
    node.append(one.element);
    $effect(() => one.draw());
    const watch = new ResizeObserver(() => one.fit());
    watch.observe(node);
    return () => {
      watch.disconnect();
      one.element.remove();
    };
  };

  const dark = matchMedia("(prefers-color-scheme: dark)");
  $effect(() => {
    void theme();
    const paint = () => it.paint();
    untrack(paint);
    dark.addEventListener("change", paint);
    return () => dark.removeEventListener("change", paint);
  });

  const first = (node: HTMLElement) => node.focus();
</script>

<section aria-label="Console of {name}">
  <header>
    <Icon sign="machines" />
    {#if vm}<button class="link" onclick={() => select({ kind: "vm", id: vm.id })}><strong>{name}</strong></button>{:else}<strong>{name}</strong>{/if}
    <span class="where">console{host ? `, through ${host}` : ""}</span>
    <span class="state" role="status"><span class="dot {STATES[it.state][0]}"></span>{STATES[it.state][1]}</span>
    <span class="space"></span>
    {#if it.state === "open"}
      {#if !it.asks && (it.room.cols !== it.told.cols || it.room.rows !== it.told.rows)}
        <button
          class="size"
          onclick={() => it.tell()}
          title="The machine does not know how much room there is here. This types the command that tells it; Enter sends it off.">Fit to {it.room.cols} × {it.room.rows}</button
        >
      {/if}
      <button onclick={() => it.close("leave")}>Disconnect</button>
    {:else if vm && cloud.me.console}
      <button onclick={() => it.connect()} disabled={it.state === "opening"}>{it.says ? "Connect again" : "Connect"}</button>
    {/if}
  </header>
  {#if it.asks}
    <div class="note" role="alert">
      <p>Whoever opens it next finds the shell as you leave it. To log out there first, type <kbd>exit</kbd>.</p>
      <button {@attach first} onclick={() => ((it.asks = ""), it.focus())}>Stay</button>
      <button onclick={() => it.close(it.asks || "leave", true)}>{it.asks === "end" ? "Close anyway" : "Disconnect anyway"}</button>
    </div>
  {:else if it.says}
    <div class="note" role="status"><p>{it.says}</p></div>
  {/if}
  <!-- All keys are for the machine, but those that lead out of it. -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="drawn" {@attach drawn} onkeydown={(event) => passes(event) || event.stopPropagation()}></div>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  header,
  .note {
    display: flex;
    flex: none;
    gap: 0.6rem;
    align-items: center;
    min-height: 1.95rem;
    padding: 0.2rem 0.5rem 0.2rem 0.9rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  header > :not(.where) {
    flex: none;
    white-space: nowrap;
  }
  .where {
    overflow: hidden;
    color: var(--muted-text);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state {
    display: flex;
    gap: 0.4rem;
    align-items: center;
  }
  .space {
    flex: 1 !important;
  }
  button:not(.link) {
    min-height: 1.6rem;
    padding-block: 0.1rem;
  }
  .size {
    border: 0;
    color: var(--muted-text);
  }
  .note {
    background: var(--tint);
  }
  p {
    flex: 1;
    margin: 0;
  }
  .note button {
    flex: none;
  }
  kbd {
    font-family: ui-monospace, monospace;
    font-weight: 600;
  }
  .drawn {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    padding: 0.4rem 0 0.4rem 0.9rem;
  }
  .drawn > :global(div) {
    height: 100%;
    overflow: hidden;
  }
  @media (max-width: 900px) {
    .where {
      display: none;
    }
    .note {
      flex-wrap: wrap;
    }
    .note p {
      flex: 1 0 100%;
    }
  }
</style>
