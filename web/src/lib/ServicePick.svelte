<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One service: a usual one by its name, or ports of one's own. -->
<script lang="ts">
  import { CHOICES, serviceOf, typed, type Draft } from "./rules";

  let { draft = $bindable(), all = true, tried = false }: { draft: Draft; all?: boolean; /** Somebody tried to save: what is wrong shows. */ tried?: boolean } = $props();

  const wrong = $derived(typed(draft.what) && !serviceOf(draft) ? "A port from 1 to 65535, or two such as 8000-8100." : "");
  const refuse = (node: HTMLInputElement) => node.setCustomValidity(wrong);
</script>

<select bind:value={draft.what} aria-label="Service">
  {#each CHOICES.filter((choice) => all || choice.what !== "all") as { what, label } (what)}
    <option value={what}>{label}</option>
  {/each}
</select>
{#if typed(draft.what)}
  <input {@attach refuse} bind:value={draft.ports} required maxlength="11" inputmode="numeric" placeholder={all ? "8000-8100" : "8000"} aria-label="Ports" aria-invalid={tried && wrong ? "true" : undefined} />
{/if}

<style>
  select {
    flex: 1;
    min-width: 0;
  }
  input {
    width: 7rem;
  }
</style>
