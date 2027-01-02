<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Asks before something typed is lost, or a shell is left behind. -->
<script lang="ts">
  import { question, saveAndLeave, throwAway } from "./drafts.svelte";

  const asked = $derived(question());

  const modal = (node: HTMLDialogElement) => {
    const before = document.activeElement;
    node.showModal();
    return () => {
      node.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  };
</script>

{#if asked}
  <!-- Escape means: stay. It must not reach the page, where it closes the panel. -->
  <dialog
    {@attach modal}
    aria-labelledby="leave"
    oncancel={(event) => (event.preventDefault(), asked.answer(false))}
    onkeydown={(event) => event.key === "Escape" && event.stopPropagation()}
  >
    {#if asked.about === "changes"}
      <h2 id="leave">Keep your changes to {asked.name}?</h2>
      <p>They are not saved yet.</p>
      <div class="actions">
        <button class="main" onclick={saveAndLeave}>Save</button>
        <button onclick={throwAway}>Throw away</button>
        <button onclick={() => asked.answer(false)}>Keep editing</button>
      </div>
    {:else}
      <h2 id="leave">Are you done in {asked.name}?</h2>
      <p>Signing out closes the console, but does not log you out in the machine: whoever opens it next finds the shell as you leave it. To log out there first, type <kbd>exit</kbd>.</p>
      <div class="actions">
        <button class="main" onclick={() => asked.answer(false)}>Stay</button>
        <button onclick={() => asked.answer(true)}>Sign out anyway</button>
      </div>
    {/if}
  </dialog>
{/if}

<style>
  dialog {
    max-width: 27rem;
    padding: 1.25rem;
    border: 1px solid var(--field);
    border-radius: 6px;
    background: var(--surface);
    color: var(--fg);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 60%);
  }
  h2::first-letter {
    text-transform: none;
  }
  p {
    margin: 0.5rem 0 1rem;
  }
  kbd {
    font-family: ui-monospace, monospace;
    font-weight: 600;
  }
</style>
