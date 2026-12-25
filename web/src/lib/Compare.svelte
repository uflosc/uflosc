<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What a text would change: the preview of `uflosc preview`, beside its picture. Applied is what is shown here, or nothing. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type Picture, type Preview, type Selection } from "./api";
  import Changes from "./Changes.svelte";

  let {
    cloud,
    text: file,
    operator,
    picture = $bindable(),
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    text: File;
    operator: boolean;
    picture: Picture | null;
    done: () => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  /** No cloud says that much; something else was dropped by mistake. */
  const MAX = 1024 * 1024;

  let preview = $state.raw<Preview | null>(null);
  let body = $state<string | null>(null);
  let problem = $state("");
  /** Why it was not applied: stays until something else is shown or tried. */
  let refused = $state("");
  let newer = $state.raw<Preview | null>(null);
  let named = $state<string[]>([]);
  let busy = $state(false);
  let applied = $state(false);
  let asked = 0;

  const gone = $derived(
    preview?.changes.filter((change) => change.happens === "removed" && change.what.startsWith("vm.")).map((change) => change.what.slice(3)) ?? [],
  );
  const sent = () => ({
    headers: { "content-type": file.name.toLowerCase().endsWith(".json") ? "application/json" : "application/toml" },
    body: body!,
    bodySerializer: (text: unknown) => text as string,
  });

  /** Shows a preview that somebody can agree to. */
  function show(next: Preview) {
    if (next.code !== preview?.code) {
      [named, refused] = [[], ""];
      select(null);
    }
    [preview, picture, newer] = [next, next.picture, null];
  }

  async function look() {
    if (body === null) return;
    const mine = ++asked;
    try {
      const { data, error } = await api.POST("/api/v1/description/preview", sent());
      if (mine !== asked) return;
      problem = data ? "" : (error?.error ?? "The server gives no preview.");
      if (!data) return;
      // What somebody is reading is not swapped for something else.
      if (!preview || data.code === preview.code || applied) show(data);
      else newer = data;
    } catch {
      if (mine === asked) problem = "The server cannot be reached.";
    }
  }

  $effect(() => {
    if (file.size > MAX) problem = "This is too big for the text of a cloud.";
    else
      file.text().then(
        (text) => (body = text),
        () => (problem = "The file cannot be read."),
      );
  });

  // Whenever the cloud was read, the text may do something else.
  $effect(() => {
    void cloud;
    if (body !== null && !untrack(() => busy)) untrack(look);
  });

  async function apply() {
    if (!preview) return;
    [busy, refused] = [true, ""];
    const query = { preview: preview.code, remove: named.join(","), start: "" };
    try {
      const { error } = await api.POST("/api/v1/description/apply", { params: { query }, ...sent() });
      applied = !error;
      busy = false;
      if (error) {
        await look();
        // That the cloud has changed is said with what to do about it.
        if (!newer) refused = error.error;
      } else await done();
    } catch {
      refused = "The server cannot be reached. Whether this was applied, the latest changes say.";
    }
    busy = false;
  }
</script>

<header>
  <h2 class="file">{file.name}</h2>
  <button class="plain" onclick={close} aria-label="Close the comparison">×</button>
</header>

{#if preview}
  <p role="status">
    {#if preview.changes.length}
      {preview.changes.length === 1 ? "1 change" : `${preview.changes.length} changes`}, if this text were the plan. Nothing is changed yet.
    {:else if applied}
      Applied: the cloud is planned like this text now.
    {:else}
      Nothing would change: the cloud is planned like this text.
    {/if}
  </p>
  {#if newer}
    <div class="newer" role="alert">
      <p>The cloud has changed meanwhile, so this text would do something else now.</p>
      <button onclick={() => show(newer!)}>Show it as it is now</button>
    </div>
  {/if}
  <Changes {...preview} {select} />
  {#if preview.changes.length && operator}
    <section>
      <h3>Make it the plan</h3>
      {#each gone as name (name)}
        <label class="check"><input type="checkbox" bind:group={named} value={name} /> Remove the machine <strong>{name}</strong></label>
      {/each}
      <p><small>All of it at once, or nothing. The hosts follow within seconds.</small></p>
      <button class="main" onclick={apply} disabled={busy || !!newer || !!problem || named.length < gone.length}>Apply</button>
    </section>
  {:else if operator && cloud.applied?.changes !== 0}
    <section>
      <h3>Take it as applied</h3>
      <p><small>The plan stays as it is. From here on the designer shows what is changed since.</small></p>
      <button onclick={apply} disabled={busy || !!problem}>Take it as applied</button>
    </section>
  {:else if preview.changes.length}
    <p class="note">Only an operator or admin can apply it.</p>
  {/if}
{:else if !problem}
  <p>Comparing …</p>
{/if}
{#each [refused, problem].filter(Boolean) as said (said)}
  <p class="error problem" class:lines={said.includes("\n")} role="alert">{said}</p>
{/each}

<style>
  section > button {
    justify-self: start;
  }
  .file {
    overflow-wrap: anywhere;
  }
  .file::first-letter {
    text-transform: none;
  }
  header + p {
    margin-top: 1rem;
  }
  .note {
    color: var(--muted-text);
  }
  .newer {
    display: grid;
    gap: 0.5rem;
    justify-items: start;
    margin-top: 1rem;
    padding: 0.75rem;
    border: 1px solid var(--accent);
    border-radius: 4px;
  }
  .problem {
    margin-top: 1rem;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  /* The place of a mistake is pointed at from the line below. */
  .lines {
    font-family: ui-monospace, monospace;
    font-size: 0.8rem;
  }
</style>
