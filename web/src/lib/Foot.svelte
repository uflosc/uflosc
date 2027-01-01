<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The buttons of a form, always in sight at the bottom of the panel, and whether there is something to save. -->
<script lang="ts">
  let {
    form,
    fresh,
    changed,
    busy,
    problem,
    add = "Add",
    undo,
    remove,
    cancel,
  }: {
    /** The id of the form they belong to. */
    form: string;
    /** Whether it is about something new. */
    fresh: boolean;
    changed: boolean;
    busy: boolean;
    /** What the server said against it. */
    problem: string;
    /** What the button for something new says. */
    add?: string;
    undo: () => void;
    remove: () => void;
    cancel: () => void;
  } = $props();
</script>

<footer class:waits={changed && !fresh}>
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}
  <div class="actions">
    <span role="status">
      {#if !fresh}{#if changed}<strong>Not saved yet</strong>{:else}<small>Everything is saved</small>{/if}{/if}
    </span>
    {#if fresh}
      <button type="button" onclick={cancel} disabled={busy}>Cancel</button>
      <button class="main" type="submit" {form} disabled={busy}>{add}</button>
    {:else if changed}
      <button type="button" onclick={undo} disabled={busy}>Undo</button>
      <button class="main" type="submit" {form} disabled={busy}>Save</button>
    {:else}
      <button type="button" class="danger" onclick={remove} disabled={busy}>Remove</button>
    {/if}
  </div>
</footer>

<style>
  footer {
    position: sticky;
    bottom: -1rem;
    z-index: 1;
    display: grid;
    gap: 0.5rem;
    margin: auto -1rem -1rem;
    padding: 0.7rem 1rem;
    border-top: 1px solid var(--border);
    background: var(--surface);
  }
  .waits {
    border-top: 2px solid var(--accent);
    background: var(--tint);
  }
  span {
    flex: 1;
  }
</style>
