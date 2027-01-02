<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The pages. With the signs only, their names are what the signs are called. -->
<script lang="ts">
  import type { Cloud } from "./api";
  import { rail } from "./frame.svelte";
  import Icon from "./Icon.svelte";
  import { PAGES, page, type Page } from "./view.svelte";

  let {
    cloud,
    messages,
    open,
  }: {
    cloud: Cloud;
    /** How many there are. */
    messages: number;
    open: (page: Page) => void;
  } = $props();

  const counts = $derived<Record<Page, number>>({
    overview: messages,
    machines: cloud.vms.length,
    networks: cloud.networks.length,
    hosts: cloud.hosts.length,
  });
</script>

<nav aria-label="Pages" class:rail={rail()}>
  {#each PAGES as { page: one, label } (one)}
    <a href="#{one}" aria-current={page() === one ? "page" : undefined} title={rail() ? label : undefined} onclick={() => open(one)}>
      <Icon sign={one} />
      <span>{label}</span>
      {#if counts[one]}
        <small class:bad={one === "overview"}>{counts[one]}{#if one === "overview"}<span class="unseen"> messages</span>{/if}</small>
      {/if}
    </a>
  {/each}
</nav>

<style>
  nav {
    display: grid;
    flex: none;
    gap: 1px;
    padding: 0.4rem;
  }
  a {
    position: relative;
    display: flex;
    gap: 0.55rem;
    align-items: center;
    height: 1.95rem;
    padding: 0 0.5rem;
    border-radius: 3px;
    color: inherit;
    text-decoration: none;
    white-space: nowrap;
  }
  a > :global(.icon) {
    color: var(--muted-text);
  }
  a:hover {
    background: var(--hover);
  }
  a[aria-current] {
    background: var(--tint);
    box-shadow: inset 2px 0 var(--accent);
    font-weight: 600;
  }
  a[aria-current] > :global(.icon) {
    color: var(--accent);
  }
  small {
    margin-left: auto;
    font-weight: 400;
  }
  .bad {
    color: var(--bad);
    font-weight: 600;
  }
  .rail a {
    justify-content: center;
    padding: 0;
  }
  .rail a > span {
    position: fixed;
    clip-path: inset(50%);
  }
  .rail small {
    position: absolute;
    top: 0;
    right: 1px;
    font-size: 0.7rem;
  }
  .rail small:not(.bad) {
    display: none;
  }
  @media (max-width: 900px) {
    a {
      height: 2.6rem;
    }
  }
</style>
