<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- As the system is, light or dark: signs only, the same as in aktujo. -->
<script lang="ts">
  import { setTheme, theme, type Theme } from "./theme.svelte";

  const THEMES: [Theme, string][] = [
    ["system", "System"],
    ["light", "Light"],
    ["dark", "Dark"],
  ];
</script>

<div role="group" aria-label="Theme">
  {#each THEMES as [value, label] (value)}
    <button type="button" aria-pressed={theme() === value} aria-label={label} title={label} onclick={() => setTheme(value)}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        {#if value === "system"}
          <rect x="3" y="4" width="18" height="12" rx="2" /><path d="M8 20h8M12 16v4" />
        {:else if value === "light"}
          <circle cx="12" cy="12" r="4" /><path
            d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"
          />
        {:else}
          <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" />
        {/if}
      </svg>
    </button>
  {/each}
</div>

<style>
  div {
    display: flex;
    flex: none;
    gap: 2px;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 4px;
  }
  button {
    display: grid;
    place-items: center;
    width: 30px;
    height: 28px;
    padding: 2px 0 0;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 2px;
    color: var(--muted-text);
  }
  button:hover:not(:disabled) {
    border-color: transparent;
    color: var(--fg);
  }
  /* Not by its colour alone: the chosen one has a line below it. */
  button[aria-pressed="true"],
  button[aria-pressed="true"]:hover:not(:disabled) {
    border-bottom-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  @media (forced-colors: active) {
    button {
      border-bottom-color: Canvas;
    }
    button[aria-pressed="true"],
    button[aria-pressed="true"]:hover:not(:disabled) {
      border-bottom-color: Highlight;
    }
  }
</style>
