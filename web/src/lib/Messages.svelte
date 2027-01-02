<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What needs somebody, each with the way to where something is done about it. -->
<script lang="ts">
  import type { Selection } from "./api";
  import type { Message } from "./messages";

  let { all, select }: { all: Message[]; select: (selection: Selection) => void } = $props();
</script>

<ul>
  {#each all as { state, name, text, about }, at (at)}
    <li>
      <span class="dot {state}"></span>
      {#if about}<button class="link" onclick={() => select(about)}>{name}</button>{:else}<strong>{name}</strong>{/if}
      <span>{text}</span>
    </li>
  {:else}
    <li class="none">Nothing needs you.</li>
  {/each}
</ul>

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: auto minmax(6rem, 13rem) 1fr;
    gap: 0.1rem 0.6rem;
    padding: 0.35rem 0;
    border-bottom: 1px solid var(--border);
    overflow-wrap: anywhere;
  }
  li:last-child {
    border: 0;
  }
  .dot {
    margin-top: 0.35rem;
  }
  button {
    font-weight: 600;
  }
  .none {
    display: block;
    color: var(--muted-text);
  }
  @media (max-width: 900px) {
    li {
      grid-template-columns: auto 1fr;
    }
    li > span:last-child {
      grid-column: 2;
    }
  }
</style>
