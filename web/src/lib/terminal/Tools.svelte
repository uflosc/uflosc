<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What can be done with the terminal itself, in the head of its bar. -->
<script lang="ts">
  import Icon, { type Sign } from "../Icon.svelte";
  import { inFront } from "./consoles.svelte";
  import { asks, begin, session } from "./sessions.svelte";

  const ALL: [Sign, string, string, () => void][] = [
    ["search", "Find in the output", "", () => (asks.what = "find")],
    ["earlier", "Typed before", "Ctrl+R", () => (asks.what = "earlier")],
    ["copy", "Copy the output", "", () => (asks.what = "copy")],
    ["clear", "Clear the output", "Ctrl+L", () => (inFront() ?? session()).clear()],
    ["plus", "Another terminal", "", () => (begin(), (asks.what = "focus"))],
  ];
  // What is typed in a console is kept nowhere, and what it shows is not searched.
  const some = $derived(inFront() ? ALL.filter(([sign]) => sign !== "search" && sign !== "earlier") : ALL);
</script>

<div role="group" aria-label="Terminal">
  {#each some as [sign, label, keys, act] (sign)}
    <button type="button" class="sign" aria-label={label} title={keys && !inFront() ? `${label} (${keys})` : label} onclick={act}><Icon {sign} /></button>
  {/each}
</div>

<style>
  div {
    display: flex;
    flex: none;
  }
</style>
