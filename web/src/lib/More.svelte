<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A part of a form that is rarely needed: closed it says what is in it. -->
<script lang="ts">
  import { untrack, type Snippet } from "svelte";

  let {
    title,
    says,
    open = false,
    wrong = false,
    children,
  }: {
    title: string;
    /** What is in it, in a few words. */
    says: string;
    /** Open from the start. */
    open?: boolean;
    /** Something in it is wrong: it opens. */
    wrong?: boolean;
    children: Snippet;
  } = $props();

  let shown = $state(untrack(() => open));
  $effect(() => {
    if (wrong) shown = true;
  });
</script>

<details bind:open={shown}>
  <summary><span>{title}</span> <small>{says}</small></summary>
  <div>{@render children()}</div>
</details>

<style>
  details {
    border-top: 1px solid var(--border);
  }
  summary {
    display: flex;
    gap: 0.6rem;
    align-items: baseline;
    padding: 0.7rem 0;
    font-weight: 600;
    list-style: none;
    cursor: pointer;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::before {
    content: "▸";
    flex: none;
    width: 0.8rem;
    color: var(--muted-text);
  }
  details[open] > summary::before {
    content: "▾";
  }
  summary:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  small {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-weight: 400;
    text-align: end;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  div {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.8rem;
    padding-bottom: 1.1rem;
  }
</style>
