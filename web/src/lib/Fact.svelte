<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How one thing is, and below it what that means and what to do. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let { state, title, children }: { state: string; title: string; children?: Snippet } = $props();
</script>

<div class="fact">
  <span class="dot {state}"></span>
  <strong>{title}</strong>
  {#if children}<div>{@render children()}</div>{/if}
</div>

<style>
  .fact {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 0.45rem 0.55rem;
  }
  .dot {
    margin-top: 0.3rem;
  }
  div > div {
    display: grid;
    grid-column: 2;
    gap: 0.5rem;
    justify-items: stretch;
    overflow-wrap: anywhere;
  }
  div > div > :global(button) {
    justify-self: start;
  }
</style>
