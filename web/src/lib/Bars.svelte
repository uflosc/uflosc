<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Shows and hides the bars around the middle: signs only, like the theme beside them. -->
<script lang="ts">
  import { shown, toggle, type Bar } from "./frame.svelte";
  import Icon from "./Icon.svelte";

  const BARS: [Bar, string][] = [
    ["left", "Left bar: views and the cloud"],
    ["bottom", "Bottom bar: terminal, messages, events and changes"],
    ["right", "Right bar: properties"],
  ];
</script>

<div class="signs" role="group" aria-label="Bars">
  {#each BARS as [bar, label], at (bar)}
    <button
      type="button"
      aria-pressed={shown(bar)}
      aria-label={label}
      aria-keyshortcuts="Alt+Shift+{at + 1}"
      title="{label} (Alt+Shift+{at + 1})"
      onclick={() => toggle(bar)}
    >
      <Icon sign={bar} on={shown(bar)} />
    </button>
  {/each}
</div>
