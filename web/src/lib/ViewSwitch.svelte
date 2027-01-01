<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan drawn or as lists. -->
<script lang="ts">
  import { setView, view } from "./view.svelte";
</script>

<div class="choice" role="group" aria-label="View">
  <button type="button" aria-pressed={view() === "designer"} onclick={() => setView("designer")}>
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="3" y="3" width="8" height="6" /><rect x="13" y="15" width="8" height="6" /><path d="M7 9v9h6" />
    </svg>
    Designer
  </button>
  <button type="button" aria-pressed={view() === "list"} onclick={() => setView("list")}>
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 6h13M8 12h13M8 18h13M3 6h1M3 12h1M3 18h1" /></svg>
    List
  </button>
</div>
