<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The signs: all drawn the same way. What one means, the words beside it or the name of its button say. -->
<script lang="ts" module>
  const SIGNS = {
    overview: "M4 4h7v7H4zM13 4h7v4h-7zM13 11h7v9h-7zM4 14h7v6H4z",
    machines: "M4 4h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM8 20h8M12 16v4",
    networks: "M14 5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM7 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM21 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM12 7v5M12 12l-6 4.5M12 12l6 4.5",
    hosts: "M3 4h18v6H3zM3 14h18v6H3zM7 7h.01M7 17h.01",
    rule: "M4 12h15M14 7l5 5-5 5",
    plus: "M12 5v14M5 12h14",
    close: "M6 6l12 12M18 6L6 18",
    search: "M17.5 11a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0zM16 16l4.5 4.5",
    leave: "M14 4H5v16h9M10 12h11M17 8l4 4-4 4",
    narrow: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM8 4v16M16 9l-3 3 3 3",
    wide: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM8 4v16M13 9l3 3-3 3",
    left: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM9 4v16",
    bottom: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM3 14h18",
    right: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM15 4v16",
  };
  /** The part of a sign that is filled while what it stands for is on. */
  const FILLS: Partial<Record<Sign, string>> = { left: "M4 5h5v14H4z", bottom: "M4 14h16v5H4z", right: "M15 5h5v14h-5z" };
  export type Sign = keyof typeof SIGNS;
</script>

<script lang="ts">
  let { sign, on = false }: { sign: Sign; on?: boolean } = $props();
</script>

<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
  {#if on && FILLS[sign]}<path class="fill" d={FILLS[sign]} />{/if}
  <path d={SIGNS[sign]} />
</svg>

<style>
  .fill {
    fill: currentColor;
    stroke: none;
  }
</style>
