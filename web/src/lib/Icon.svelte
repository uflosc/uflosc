<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The signs: all drawn the same way. What one means, the words beside it or the name of its button say. -->
<script lang="ts" module>
  const SIGNS = {
    overview: "M4 4h7v7H4zM13 4h7v4h-7zM13 11h7v9h-7zM4 14h7v6H4z",
    machines: "M4 4h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM8 20h8M12 16v4",
    networks: "M14 5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM7 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM21 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM12 7v5M12 12l-6 4.5M12 12l6 4.5",
    hosts: "M3 4h18v6H3zM3 14h18v6H3zM7 7h.01M7 17h.01",
    domains: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM3 12h18M12 3c3 3 3.5 6 3.5 9s-.5 6-3.5 9c-3-3-3.5-6-3.5-9s.5-6 3.5-9z",
    devices: "M5 5h14v10H5zM2 19h20M10 15v.01M14 15v.01",
    access: "M13 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0zM2 20c0-4 3-6 7-6s7 2 7 6M16 4.5a4 4 0 0 1 0 7M18.5 14.5c2.2.8 3.5 2.6 3.5 5.5",
    history: "M4 12a8 8 0 1 0 2.5-5.8L4 8.5M4 4v4.5h4.5M12 8v4.5l3 2",
    rule: "M4 12h15M14 7l5 5-5 5",
    plus: "M12 5v14M5 12h14",
    terminal: "M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM7 9l3 3-3 3M12 15h5",
    earlier: "M4 12a8 8 0 1 0 2.5-5.8L4 8.5M4 4v4.5h4.5M12 8v4.5l3 2",
    copy: "M9 9h11v11H9zM15 9V4H4v11h5",
    clear: "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13M10.5 11v5M13.5 11v5",
    close: "M6 6l12 12M18 6L6 18",
    search: "M17.5 11a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0zM16 16l4.5 4.5",
    person: "M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0zM4 21c0-4 3.5-6 8-6s8 2 8 6",
    settings: "M4 7h9M17 7h3M4 17h3M11 17h9M17 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM11 17a2 2 0 1 1-4 0 2 2 0 0 1 4 0z",
    keys: "M4 6h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1zM7 10h.01M11 10h.01M15 10h.01M8 14h8",
    book: "M5 4h13v16H6.5A1.5 1.5 0 0 1 5 18.5zM5 18.5A1.5 1.5 0 0 1 6.5 17H18",
    text: "M6 3h8l4 4v14H6zM9 12h6M9 16h6",
    outside: "M14 5h5v5M19 5l-8 8M17 14v5H5V7h5",
    leave: "M14 4H5v16h9M10 12h11M17 8l4 4-4 4",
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
