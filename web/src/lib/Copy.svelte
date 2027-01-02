<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A text to enter elsewhere, whole, and a button that copies it. -->
<script lang="ts">
  let { text, what }: { text: string; /** What it is, for those who hear the page. */ what: string } = $props();

  let code = $state<HTMLElement>();
  let says = $state("");
  let timer = 0;

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      says = "Copied";
    } catch {
      // Without HTTPS the browser does not let the page do it: then it is marked, and the keyboard copies.
      getSelection()?.selectAllChildren(code!);
      says = "Marked";
    }
    clearTimeout(timer);
    timer = window.setTimeout(() => (says = ""), 2500);
  }
</script>

<div class="copy">
  <code bind:this={code}>{text}</code>
  <button type="button" onclick={copy} aria-label="Copy {what}">{says || "Copy"}</button>
  <span class="unseen" role="status">{says}</span>
</div>

<style>
  .copy {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    padding: 0.3rem 0.3rem 0.3rem 0.55rem;
    border: 1px solid var(--border);
    border-radius: 4px;
    background: var(--bg);
  }
  code {
    flex: 1;
    min-width: 0;
    font-size: 0.8rem;
    overflow-wrap: anywhere;
    /* A text may have several lines. */
    white-space: pre-wrap;
  }
  button {
    flex: none;
    min-width: 4.2rem;
  }
</style>
