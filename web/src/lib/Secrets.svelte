<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Secrets that were made now, with what else the other side needs. Shown once and kept nowhere. -->
<script lang="ts">
  import Copy from "./Copy.svelte";
  import Modal from "./Modal.svelte";
  import type { Handed } from "./handed.svelte";

  let { zone, label, also, addresses, secrets, close }: Handed & { close: () => void } = $props();
</script>

<Modal title="Enter this at the other side" {close} firm>
  <p class="once"><strong>The secret is shown only now.</strong> Nobody can look it up again, not even here. If it gets lost, make a new key.</p>
  <dl>
    <dt>Zone</dt>
    <dd><Copy text={zone} what="the zone" /></dd>
    <dt>{label} <small>{also}</small></dt>
    <dd>{#each addresses as address (address)}<Copy text={address} what={address} />{/each}</dd>
    {#each secrets as { name, algorithm, secret } (name)}
      <dt>Name of the key</dt>
      <dd><Copy text={name} what="the name of the key" /></dd>
      <dt>Algorithm</dt>
      <dd><Copy text={algorithm} what="the algorithm" /></dd>
      <dt>Secret</dt>
      <dd><Copy text={secret} what="the secret" /></dd>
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
    display: grid;
    gap: 0.35rem;
  }
  .actions {
    justify-content: end;
    margin-top: 1rem;
  }
</style>
