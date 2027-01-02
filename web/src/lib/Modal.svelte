<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Something to look at or set, over the page. Escape and a click beside it close it, and the focus goes back to where it was. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    title,
    close,
    firm = false,
    children,
  }: {
    title: string;
    close: () => void;
    /** Only its own button closes it: what it shows is not seen again. */
    firm?: boolean;
    children: Snippet;
  } = $props();
  const uid = $props.id();

  const modal = (node: HTMLDialogElement) => {
    const before = document.activeElement;
    node.showModal();
    return () => {
      node.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  };
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  {@attach modal}
  aria-labelledby={uid}
  oncancel={(event) => (event.preventDefault(), firm || close())}
  onkeydown={(event) => event.key === "Escape" && (event.stopPropagation(), firm && event.preventDefault())}
  onclick={(event) => event.target === event.currentTarget && !firm && close()}
>
  <header>
    <h2 id={uid}>{title}</h2>
    {#if !firm}<button class="sign" onclick={close} aria-label="Close" title="Close"><Icon sign="close" /></button>{/if}
  </header>
  <div class="inside">{@render children()}</div>
</dialog>

<style>
  dialog {
    width: min(31rem, calc(100vw - 1.5rem));
    max-width: none;
    max-height: calc(100dvh - 3rem);
    box-sizing: border-box;
    padding: 0;
    border: 1px solid var(--field);
    border-radius: 6px;
    background: var(--surface);
    color: var(--fg);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 45%);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0.6rem 0.6rem 0.6rem 1.1rem;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    margin: 0;
    font-size: 1.1rem;
  }
  .inside {
    padding: 0.4rem 1.1rem 1.1rem;
  }
</style>
