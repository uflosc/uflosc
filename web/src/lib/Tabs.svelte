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
    tabs: [key: string, label: string][];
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
  {#each tabs as [tab, says], at (tab)}
    <button
      type="button"
      role="tab"
      id="{id}-{tab}-tab"
      aria-controls="{id}-{tab}"
      aria-selected={value === tab}
      tabindex={value === tab ? 0 : -1}
      onclick={() => (value = tab)}
      onkeydown={(event) => key(event, at)}>{says}</button
    >
  {/each}
</div>

<style>
  div {
    display: flex;
    gap: 1.1rem;
    margin: 0.8rem -1rem 0;
    padding: 0 1rem;
    border-bottom: 1px solid var(--border);
  }
  button {
    padding: 0.45rem 0;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    color: var(--muted-text);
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
