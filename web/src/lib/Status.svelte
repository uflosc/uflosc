<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The line at the bottom: how the cloud is, in sight also when all bars are hidden. -->
<script lang="ts">
  import { agentOn, type Cloud } from "./api";
  import { unsavedName } from "./drafts.svelte";
  import { setTab, show } from "./frame.svelte";
  import type { Message } from "./messages";

  let { cloud, messages }: { cloud: Cloud; messages: Message[] } = $props();

  const joined = $derived(cloud.hosts.filter((host) => agentOn(cloud, host.id)));
  const online = $derived(joined.filter((host) => agentOn(cloud, host.id)!.online).length);
  const worst = $derived(messages[0]?.state);
  const typed = $derived(unsavedName());

  function open() {
    setTab("messages");
    show("bottom");
  }
</script>

<footer>
  <span class="item">
    <span class="dot {online < joined.length ? "offline" : joined.length ? "online" : ""}"></span>{online} of {cloud.hosts.length} hosts online
  </span>
  <button onclick={open}>
    <span class="dot {worst ?? "online"}"></span>{messages.length === 1 ? "1 message" : `${messages.length || "No"} messages`}
  </button>
  <span class="space"></span>
  {#if typed}<button class="waits" onclick={() => show("right")}>{typed}: not saved yet</button>{/if}
</footer>

<style>
  footer {
    display: flex;
    gap: 1rem;
    align-items: center;
    overflow: hidden;
    padding: 0 0.9rem;
    border-top: 1px solid var(--border);
    background: var(--surface);
    color: var(--muted-text);
    font-size: 0.92rem;
    white-space: nowrap;
  }
  .item,
  button {
    display: flex;
    gap: 0.4rem;
    align-items: center;
    flex: none;
  }
  button {
    min-height: 0;
    padding: 0 0.3rem;
    border: 0;
    border-radius: 2px;
  }
  button:hover:not(:disabled) {
    background: var(--hover);
    color: var(--fg);
  }
  button:focus-visible {
    outline-offset: -2px;
  }
  .space {
    flex: 1;
  }
  .waits {
    flex: 0 1 auto;
    overflow: hidden;
    color: var(--accent);
    font-weight: 600;
  }
  .dot {
    width: 8px;
    height: 8px;
  }
</style>
