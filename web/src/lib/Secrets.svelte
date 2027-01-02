<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Secrets that were made now, with what else the other side needs. Shown once and kept nowhere. -->
<script lang="ts">
  import Copy from "./Copy.svelte";
  import Modal from "./Modal.svelte";
  import type { Handed } from "./handed.svelte";

  let { title, what, entries, close }: Handed & { close: () => void } = $props();
</script>

<Modal {title} {close} firm>
  <p class="once">
    <strong>The {what} is shown only now.</strong> Nobody can look it up again, not even here. If it gets lost, make {what === "secret" ? "a new key" : "another one"}.
  </p>
  <dl>
    {#each entries as { label, also, text }, at (at)}
      <!-- Several of the same stand below one name. -->
      {#if entries[at - 1]?.label !== label}<dt>{label} {#if also}<small>{also}</small>{/if}</dt>{/if}
      <dd><Copy {text} what={label} /></dd>
    {/each}
  </dl>
  <div class="actions"><button class="main" onclick={close}>I have it</button></div>
</Modal>

<style>
  .once {
    margin: 0.7rem 0 1rem;
  }
  dl {
    grid-template-columns: minmax(6rem, 9rem) minmax(0, 1fr);
    gap: 0.5rem 0.9rem;
    align-items: start;
  }
  dt {
    padding-top: 0.4rem;
  }
  dt small {
    display: block;
  }
  dd {
    grid-column: 2;
  }
  .actions {
    justify-content: end;
    margin-top: 1rem;
  }
</style>
