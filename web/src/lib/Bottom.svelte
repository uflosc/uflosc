<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The bar below the middle: the terminal, what needs somebody, what happened by itself, and what was changed since a text was applied. -->
<script lang="ts">
  import { api, when, type Cloud, type Selection, type Since } from "./api";
  import { SIGNS } from "./Canvas.svelte";
  import Events from "./Events.svelte";
  import { setTab, tab, type Side } from "./frame.svelte";
  import type { Message } from "./messages";
  import Messages from "./Messages.svelte";
  import Tabs from "./Tabs.svelte";
  import Terminal from "./terminal/Terminal.svelte";
  import Tools from "./terminal/Tools.svelte";

  let {
    cloud,
    messages,
    select,
    compare,
    download,
    done,
  }: {
    cloud: Cloud;
    messages: Message[];
    select: (selection: Selection) => void;
    /** Draws what was changed since a text was applied. */
    compare: () => void;
    download: () => void;
    /** Something was changed. */
    done: () => Promise<void>;
  } = $props();

  const uid = $props.id();
  let since = $state.raw<Since | null>(null);
  let problem = $state("");

  // Asked again whenever the cloud was read, while somebody looks.
  $effect(() => {
    if (!cloud.applied || tab() !== "changes") return;
    let old = false;
    api.GET("/api/v1/description/since").then(
      ({ data, error }) => old || ([since, problem] = [data ?? null, error?.error ?? ""]),
      () => old || (problem = "The server cannot be reached."),
    );
    return () => (old = true);
  });
</script>

<header>
  <Tabs
    id={uid}
    label="Bottom bar"
    tabs={[
      ["terminal", "Terminal"],
      ["messages", "Messages", messages.length, messages.some(({ state }) => state === "problem")],
      ["events", "Events"],
      ["changes", "Changes", cloud.applied?.changes ?? 0],
    ]}
    bind:value={tab, (next) => setTab(next as Side)}
  />
  {#if tab() === "terminal"}<Tools />{/if}
</header>

<div class="content" class:bare={tab() === "terminal"} id="{uid}-{tab()}" role="tabpanel" aria-labelledby="{uid}-{tab()}-tab">
  {#if tab() === "terminal"}
    <Terminal {cloud} {select} {done} />
  {:else if tab() === "messages"}
    <Messages all={messages} {select} />
  {:else if tab() === "events"}
    <Events {cloud} {select} />
  {:else if !cloud.applied}
    <p>No text was applied yet, so there is nothing to compare the plan with. <button class="link" onclick={download}>Download the plan as text</button></p>
  {:else}
    <p>
      Since a text was applied, {when(cloud.applied.time_ms)}.
      {#if cloud.applied.changes}
        <button class="link" onclick={compare}>Show them in the designer</button> ·
        <button class="link" onclick={download}>Download the plan as text</button>
      {:else}Nothing was changed.{/if}
    </p>
    {#if problem}<p class="error" role="alert">{problem}</p>{/if}
    <ul>
      {#each since?.changes ?? [] as change, at (at)}
        <li class={change.happens}>
          <b title={change.happens}>{SIGNS[change.happens]}</b>
          <strong>{change.what}</strong>
          <span>
            {change.fields
              .map(({ name, before, after }) => (before && after ? `${name} ${before} → ${after}` : `${name} ${after ?? before}`))
              .join(", ")}
          </span>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  header {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    padding: 0 0.4rem 0 0.9rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  .content {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0.35rem 0.9rem;
  }
  .bare {
    display: flex;
    overflow: hidden;
    padding: 0;
  }
  p {
    padding: 0.3rem 0;
    color: var(--muted-text);
  }
  p .link {
    color: var(--fg);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 0.8rem minmax(8rem, 18rem) 1fr;
    gap: 0.1rem 0.6rem;
    padding: 0.35rem 0;
    border-bottom: 1px solid var(--border);
    overflow-wrap: anywhere;
  }
  .new b {
    color: var(--good);
  }
  .changed b {
    color: var(--accent);
  }
  .removed b {
    color: var(--bad);
  }
  @media (max-width: 900px) {
    li {
      grid-template-columns: 0.8rem 1fr;
    }
    li > span {
      grid-column: 2;
    }
  }
</style>
