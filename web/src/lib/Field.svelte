<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One field of a form: what it is, the field itself, and below it what is wrong or what helps. -->
<script lang="ts" module>
  /** What the field itself takes: `<input {...at} />`. */
  export type At = { id: string; "aria-describedby": string | undefined; "aria-invalid": "true" | undefined };
</script>

<script lang="ts">
  import type { Snippet } from "svelte";

  let { label, hint, error, children }: { label: string; hint?: string | undefined; error?: string | undefined; children: Snippet<[At]> } = $props();

  const id = $props.id();
  const at = $derived<At>({ id, "aria-describedby": error || hint ? `${id}-says` : undefined, "aria-invalid": error ? "true" : undefined });
</script>

<div class="field">
  <label for={id}>{label}</label>
  {@render children(at)}
  {#if error || hint}
    <small id="{id}-says">{#if error}<span class="error">{error}</span>{/if} {hint}</small>
  {/if}
</div>

<style>
  .field {
    display: grid;
    gap: 0.25rem;
    align-content: start;
    min-width: 0;
  }
  label {
    font-weight: 500;
  }
  .field > :global(:is(input, select, textarea)) {
    width: 100%;
  }
</style>
