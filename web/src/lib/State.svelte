<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How something is, in a word and a sign. -->
<script lang="ts">
  let {
    state,
    says = state,
  }: {
    state: string;
    /** More exactly than the state itself. */
    says?: string | undefined;
  } = $props();
</script>

<span class="state" class:bad={state === "problem"}><span class="dot {state}"></span>{says}</span>

<style>
  .state {
    display: inline-flex;
    gap: 0.45rem;
    align-items: center;
  }
  .bad {
    color: var(--bad);
  }
</style>
