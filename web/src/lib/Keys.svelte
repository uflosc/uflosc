<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The keys two name servers show each other: one, and the next one while it changes. -->
<script lang="ts">
  import Field from "./Field.svelte";
  import { ALGORITHMS, freshKey, type Key } from "./keys";

  let {
    keys = $bindable(),
    at: wrong,
    one = false,
    without,
    change,
  }: {
    keys: Key[];
    /** What the server said against a field. */
    at: (field: string) => string | undefined;
    /** There is exactly one: another can take its place, and it cannot go. */
    one?: boolean;
    /** What it means to have none; left out where there is always one. */
    without?: string;
    /** How one is changed for the next. */
    change?: string | undefined;
  } = $props();

  const uid = $props.id();
</script>

<div class="keys" role="group" aria-labelledby="{uid}-keys">
  <strong id="{uid}-keys">{keys.length > 1 ? "Keys" : "Key"}</strong>
  {#each keys as key, at (key)}
    <div class="key">
      <div class="line">
        {#if key.by === "kept"}
          <span>{key.name} <small>{key.algorithm}</small></span>
        {:else}
          <Field label="Who makes it">
            {#snippet children(field)}
              <select {...field} bind:value={key.by}>
                <option value="us">uflosc makes the secret</option>
                <option value="them">They made one</option>
              </select>
            {/snippet}
          </Field>
        {/if}
        {#if !one}
          <button type="button" class="plain" onclick={() => keys.splice(at, 1)} aria-label="Remove {key.name || 'this key'}">×</button>
        {:else if key.by === "kept"}
          <button type="button" onclick={() => (keys[at] = freshKey())}>Another key</button>
        {/if}
      </div>
      {#if key.by !== "kept"}
        <Field label="Its name" error={wrong(`keys.${at}.name`)} hint="The same at both sides.">
          {#snippet children(field)}
            <input
              {...field}
              bind:value={key.name}
              maxlength="253"
              spellcheck="false"
              autocapitalize="off"
              placeholder={key.by === "us" ? "one is made up" : "key.example.net"}
            />
          {/snippet}
        </Field>
        {#if key.by === "them"}
          <Field label="Its secret, in base64" error={wrong(`keys.${at}.secret`)}>
            {#snippet children(field)}
              <input {...field} bind:value={key.secret} maxlength="200" autocomplete="off" spellcheck="false" autocapitalize="off" />
            {/snippet}
          </Field>
        {/if}
        <Field label="For">
          {#snippet children(field)}
            <select {...field} bind:value={key.algorithm}>
              {#each ALGORITHMS as algorithm (algorithm)}<option value={algorithm}>{algorithm}{algorithm === ALGORITHMS[0] ? "" : ", if they ask for it"}</option>{/each}
            </select>
          {/snippet}
        </Field>
      {/if}
    </div>
  {:else}
    {#if without}<p class="error">{without}</p>{/if}
  {/each}
  {#if wrong("keys") && !wrong("keys.0") && !wrong("keys.1")}<p class="error">{wrong("keys")}</p>{/if}
  <!-- The next one is for a key that is in use already. -->
  {#if !one && keys.length < 2 && (change || !keys.length)}
    <button type="button" onclick={() => keys.push(freshKey())}>{keys.length ? "Add the next key" : "Add a key"}</button>
    {#if keys.length}
      <small>{change}</small>
    {/if}
  {/if}
</div>

<style>
  .keys,
  .key {
    display: grid;
    gap: 0.6rem;
  }
  .keys > button {
    justify-self: start;
  }
  .key {
    padding: 0.7rem;
    border: 1px solid var(--border);
    border-radius: 4px;
    overflow-wrap: anywhere;
  }
  .line {
    display: flex;
    gap: 0.5rem;
    align-items: end;
    justify-content: space-between;
  }
  .line > :global(.field) {
    flex: 1;
  }
</style>
