<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Changes of the plan and what follows from them, one below the other. -->
<script lang="ts">
  import type { Preview, Selection } from "./api";
  import { SIGNS } from "./Canvas.svelte";

  let {
    changes,
    reach,
    picture,
    apart = [],
    pending = [],
    select,
  }: Pick<Preview, "changes" | "reach" | "picture"> &
    Partial<Pick<Preview, "apart" | "pending">> & { select: (selection: Selection) => void } = $props();

  const lists = $derived(
    [
      { title: "No longer reached", entries: reach.filter((r) => r.lost.length).map((r) => `${r.from} → ${r.to}: ${r.lost.join(", ")}`) },
      { title: "Reached in addition", entries: reach.filter((r) => r.gained.length).map((r) => `${r.from} → ${r.to}: ${r.gained.join(", ")}`) },
      { title: "Not as planned today, and left as it is", entries: apart.map(({ what, note }) => `${what}: ${note}`) },
      { title: "Asked for before, and still on its way", entries: pending.map(({ what, note }) => `${what}: ${note}`) },
    ].filter(({ entries }) => entries.length),
  );

  /** Lights a network or machine in the picture. */
  function light(what: string, removed: boolean) {
    const [kind, name] = [what.startsWith("vm.") ? "vm" : "network", what.slice(what.indexOf(".") + 1)] as const;
    // One that goes and one that comes may have the same name.
    const thing = picture[kind === "vm" ? "vms" : "networks"].find(
      (thing) => thing.name === name && (picture.happens[thing.id] === "removed") === removed,
    );
    if (thing) select({ kind, id: thing.id });
  }
</script>

{#if changes.length}
  <ul>
    {#each changes as change, at (at)}
      <li class={change.happens}>
        <div class="what">
          <span class="sign" title={change.happens}>{SIGNS[change.happens]}</span>
          {#if change.what.startsWith("rule ")}
            <strong>{change.what}</strong>
          {:else}
            <button class="link" onclick={() => light(change.what, change.happens === "removed")}><strong>{change.what}</strong></button>
          {/if}
        </div>
        {#if change.fields.length}
          <dl>
            {#each change.fields as { name, before, after }, at (at)}
              <dt>{name}</dt>
              <dd>
                {#if before && after}{before} → {after}
                {:else if change.happens === "changed"}{after ? `+ ${after}` : `− ${before}`}
                {:else}{after ?? before}{/if}
              </dd>
            {/each}
          </dl>
        {/if}
        {#each change.notes as note, at (at)}<p class="note">{note}</p>{/each}
      </li>
    {/each}
  </ul>
{/if}
{#each lists as { title, entries } (title)}
  <section>
    <h3>{title}</h3>
    <ul class="plainly">{#each entries as entry, at (at)}<li>{entry}</li>{/each}</ul>
  </section>
{/each}

<style>
  ul {
    display: grid;
    gap: 1rem;
    margin: 1rem 0 0;
    padding: 0;
    list-style: none;
  }
  ul.plainly {
    gap: 0.35rem;
    margin: 0;
    overflow-wrap: anywhere;
  }
  ul:not(.plainly) > li {
    display: grid;
    gap: 0.35rem;
    padding-left: 0.75rem;
    border-left: 3px solid var(--mark);
  }
  .new {
    --mark: var(--good);
  }
  .changed {
    --mark: var(--accent);
  }
  .removed {
    --mark: var(--bad);
  }
  .what {
    display: flex;
    gap: 0.5rem;
    overflow-wrap: anywhere;
  }
  .sign {
    color: var(--mark);
    font-weight: 700;
  }
  .note {
    color: var(--muted-text);
  }
</style>
