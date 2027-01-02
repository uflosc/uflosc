<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A text as a QR code, drawn here. Dark on light in both themes, with the margin cameras want. -->
<script lang="ts">
  import { encode } from "uqr";

  let { text, what }: { text: string; /** What it is, for those who hear the page. */ what: string } = $props();

  const code = $derived(encode(text, { ecc: "M", border: 4 }));
  const dark = $derived(code.data.flatMap((row, y) => row.flatMap((on, x) => (on ? `M${x} ${y}h1v1h-1z` : []))).join(""));
</script>

<svg viewBox="0 0 {code.size} {code.size}" role="img" aria-label={what} shape-rendering="crispEdges">
  <rect width="100%" height="100%" fill="#fff" />
  <path d={dark} fill="#000" />
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    max-width: 19rem;
    border-radius: 4px;
  }
</style>
