<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The edge of a bar, to drag it wider or higher; with the keyboard the arrows do. A double click or Enter: as it was at first. -->
<script lang="ts">
  import { SIZES, rail, setSize, size, usualSize, type Bar } from "./frame.svelte";

  let { bar, label }: { bar: Bar; label: string } = $props();

  const upright = $derived(bar !== "bottom");
  let drag = $state<{ from: number; was: number } | null>(null);
  const at = (event: PointerEvent) => (upright ? event.clientX : event.clientY);
  // Away from the edge of the window a bar grows.
  const way = $derived(bar === "left" ? 1 : -1);

  function grab(event: PointerEvent) {
    if (event.button !== 0) return;
    event.preventDefault();
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
    drag = { from: at(event), was: size(bar) };
  }

  function key(event: KeyboardEvent) {
    const steps: Record<string, number> = upright ? { ArrowLeft: -16, ArrowRight: 16 } : { ArrowUp: -16, ArrowDown: 16 };
    const step = steps[event.key];
    if (event.key === "Enter") usualSize(bar);
    else if (step) setSize(bar, rail() && bar === "left" && step > 0 ? SIZES.left.least : size(bar) + step * way);
    else return;
    event.preventDefault();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="grip"
  class:upright
  class:held={drag}
  style:left={bar === "right" ? "-3px" : bar === "bottom" ? "0" : undefined}
  style:right={bar === "left" ? "-3px" : bar === "bottom" ? "0" : undefined}
  role="separator"
  tabindex="0"
  aria-label={label}
  aria-orientation={upright ? "vertical" : "horizontal"}
  aria-valuenow={size(bar)}
  aria-valuemin={SIZES[bar].least}
  aria-valuemax={SIZES[bar].most}
  title="Drag; double click: as at first"
  onpointerdown={grab}
  onpointermove={(event) => drag && setSize(bar, drag.was + (at(event) - drag.from) * way)}
  onpointerup={() => (drag = null)}
  onpointercancel={() => (drag = null)}
  ondblclick={() => usualSize(bar)}
  onkeydown={key}
></div>

<style>
  .grip {
    position: absolute;
    z-index: 4;
    top: -3px;
    height: 6px;
    touch-action: none;
    cursor: row-resize;
  }
  .upright {
    top: 0;
    bottom: 0;
    width: 6px;
    height: auto;
    cursor: col-resize;
  }
  .grip:is(:hover, :focus-visible, .held) {
    outline: 0;
    background: var(--accent);
  }
</style>
