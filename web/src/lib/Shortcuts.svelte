<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import Modal from "./Modal.svelte";
  import { KEYS } from "./shortcuts";

  let { close }: { close: () => void } = $props();
</script>

<Modal title="Keyboard shortcuts" {close}>
  {#each KEYS as [title, keys] (title)}
    <h3>{title}</h3>
    <dl>
      {#each keys as [key, does] (key)}
        <dt>{does}</dt>
        <dd><kbd>{key}</kbd></dd>
      {/each}
    </dl>
  {/each}
</Modal>

<style>
  h3 {
    margin: 0.9rem 0 0.2rem;
    font-size: 1rem;
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    margin: 0;
  }
  dt,
  dd {
    margin: 0;
    padding: 0.3rem 0;
  }
  dd {
    text-align: end;
  }
  kbd {
    padding: 0.1rem 0.45rem;
    border: 1px solid var(--border);
    border-radius: 3px;
    background: var(--bg);
    font: inherit;
  }
</style>
