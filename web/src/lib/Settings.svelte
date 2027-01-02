<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How this browser shows the cloud. Nothing of it changes the cloud, and nobody else sees it. -->
<script lang="ts">
  import { rail, resetFrame, setRail } from "./frame.svelte";
  import Modal from "./Modal.svelte";
  import { forget, keeps, lines, setKeep } from "./terminal/earlier.svelte";
  import ThemeSwitch from "./ThemeSwitch.svelte";
  import { PAGES, setStart, setView, start, view, type Page, type View } from "./view.svelte";

  let { close }: { close: () => void } = $props();
  let reset = $state(false);
</script>

<Modal title="Settings" {close}>
  <dl>
    <dt>Appearance</dt>
    <dd><ThemeSwitch /></dd>
    <dt><label for="start">Start with</label></dt>
    <dd>
      <select id="start" bind:value={start, (next) => setStart(next as Page)}>
        {#each PAGES as { page, label } (page)}<option value={page}>{label}</option>{/each}
      </select>
    </dd>
    <dt><label for="view">Show the plan as</label></dt>
    <dd>
      <select id="view" bind:value={view, (next) => setView(next as View)}>
        <option value="designer">Designer</option>
        <option value="list">List</option>
      </select>
    </dd>
    <dt><label for="rail">Left bar with signs only</label></dt>
    <dd><input id="rail" type="checkbox" bind:checked={rail, setRail} /></dd>
    <dt><label for="earlier">Keep what was typed in the terminal</label></dt>
    <dd>
      {#if lines().length}<button onclick={forget}>Forget {lines().length === 1 ? "1 line" : `${lines().length} lines`}</button>{/if}
      <input id="earlier" type="checkbox" bind:checked={keeps, setKeep} />
    </dd>
    <dt>Bars</dt>
    <dd><button onclick={() => (resetFrame(), (reset = true))}>As they were at first</button></dd>
  </dl>
  <p><small>{reset ? "The bars are as they were at first." : "Kept in this browser only."}</small></p>
  <span class="unseen" role="status">{reset ? "The bars are as they were at first." : ""}</span>
</Modal>

<style>
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 0;
    margin: 0;
  }
  dt,
  dd {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    min-height: 2.9rem;
    margin: 0;
    border-bottom: 1px solid var(--border);
  }
  dd {
    justify-content: end;
  }
  p {
    margin: 0.8rem 0 0;
  }
</style>
