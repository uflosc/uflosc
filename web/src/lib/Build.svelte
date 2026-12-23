<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How the building of an image goes: a build that hangs looks like a slow one, so it says since when it is quiet. -->
<script lang="ts">
  import { ago, type Build } from "./api";

  let { build }: { build: Build } = $props();

  // From here on omaflake warns too.
  const quiet = $derived(build.quiet_s >= 120);
</script>

<dl>
  {#if build.packages}
    <dt>Packages</dt>
    <dd>{Math.min(build.packages_done, build.packages)} of {build.packages}</dd>
  {/if}
  <dt>Last news</dt>
  <dd class:quiet>{ago(build.quiet_s)}</dd>
  {#if build.last_line}
    <dt>Last line</dt>
    <dd><code>{build.last_line}</code></dd>
  {/if}
</dl>
{#if quiet}
  <p>
    <small>
      Evaluating the recipe, writing the disk image and copying it can be quiet for many minutes. If it stays like this,
      cancel the build in omaflake on the host and press Start again.
    </small>
  </p>
{/if}

<style>
  .quiet {
    color: var(--accent);
    font-weight: 600;
  }

  code {
    font-size: 0.8rem;
  }
</style>
