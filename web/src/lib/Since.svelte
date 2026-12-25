<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What was changed since a text was last applied: what the text to keep does not say yet. -->
<script lang="ts">
  import { api, when, type Cloud, type Picture, type Selection, type Since } from "./api";
  import Changes from "./Changes.svelte";

  let {
    cloud,
    picture = $bindable(),
    download,
    select,
    close,
  }: {
    cloud: Cloud;
    picture: Picture | null;
    download: () => void;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  let since = $state.raw<Since | null>(null);
  let problem = $state("");

  // Asked again whenever the cloud was read.
  $effect(() => {
    void cloud;
    let old = false;
    api.GET("/api/v1/description/since").then(
      ({ data, error }) => {
        if (old) return;
        problem = data ? "" : (error?.error ?? "The server does not say.");
        if (data) [since, picture] = [data, data.picture];
      },
      () => old || (problem = "The server cannot be reached."),
    );
    return () => (old = true);
  });
</script>

<header>
  <h2>Changed since</h2>
  <button class="plain" onclick={close} aria-label="Close the comparison">×</button>
</header>

{#if since}
  <p role="status">
    {#if since.changes.length}
      {since.changes.length === 1 ? "1 change" : `${since.changes.length} changes`} since a text was applied, {when(since.time_ms)}.
      That text does not say {since.changes.length === 1 ? "it" : "them"}.
    {:else}
      Nothing: the plan is as it was when a text was applied, {when(since.time_ms)}.
    {/if}
  </p>
  <Changes {...since} {select} />
  {#if since.changes.length}
    <section>
      <h3>Keep {since.changes.length === 1 ? "it" : "them"}</h3>
      <p><small>Put the plan as it is now where you keep your text. Once it is applied, nothing is left here.</small></p>
      <button onclick={download}>Download as text</button>
    </section>
  {/if}
{:else if !problem}
  <p>Comparing …</p>
{/if}
{#if problem}<p class="error" role="alert">{problem}</p>{/if}

<style>
  header + p {
    margin-top: 1rem;
  }
</style>
