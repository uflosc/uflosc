<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The sides of one thing: one is shown. What a tab shows has the id `<id>-<tab>` and the role "tabpanel". -->
<script lang="ts">
  let {
    id,
    label,
    tabs,
    value = $bindable(),
  }: {
    id: string;
    label: string;
    /** With how many there are behind it, if that matters, and whether that is bad. */
    tabs: [key: string, label: string, count?: number, bad?: boolean][];
    value: string;
  } = $props();

  function key(event: KeyboardEvent, at: number) {
    const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: tabs.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const next = tabs[(to + tabs.length) % tabs.length]!;
    value = next[0];
    document.getElementById(`${id}-${next[0]}-tab`)?.focus();
  }
</script>

<div role="tablist" aria-label={label}>
  {#each tabs as [tab, says, count, bad], at (tab)}
    <button
      type="button"
      role="tab"
      id="{id}-{tab}-tab"
      aria-controls="{id}-{tab}"
      aria-selected={value === tab}
      tabindex={value === tab ? 0 : -1}
      onclick={() => (value = tab)}
      onkeydown={(event) => key(event, at)}>{says}{#if count}&nbsp;<small class:bad>{count}</small>{/if}</button
    >
  {/each}
</div>

<style>
  div {
    display: flex;
    gap: 1.1rem;
  }
  button {
    padding: 0.45rem 0;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    color: var(--muted-text);
    white-space: nowrap;
  }
  .bad {
    color: var(--bad);
    font-weight: 600;
  }
  button:hover:not(:disabled) {
    border-color: transparent;
    color: var(--fg);
  }
  button[aria-selected="true"],
  button[aria-selected="true"]:hover:not(:disabled) {
    border-bottom-color: var(--accent);
    color: var(--fg);
    font-weight: 600;
  }
</style>
