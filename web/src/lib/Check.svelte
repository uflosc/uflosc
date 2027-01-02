<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- When something was looked up, and a button to do it again. -->
<script lang="ts">
  import { ago, api } from "./api";

  let {
    kind,
    name,
    checked,
    done,
  }: { kind: "zones" | "ways" | "redirects" | "updates"; /** Or the id. */ name: string; checked: number | null | undefined; done: () => Promise<void> } = $props();

  let busy = $state(false);
  let problem = $state("");
  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 10_000);
    return () => clearInterval(timer);
  });

  async function look() {
    busy = true;
    problem = "";
    const params = { path: { name } };
    const ask = {
      zones: () => api.POST("/api/v1/zones/{name}/check", { params }),
      ways: () => api.POST("/api/v1/ways/{name}/check", { params }),
      redirects: () => api.POST("/api/v1/redirects/{id}/check", { params: { path: { id: name } } }),
      updates: () => api.POST("/api/v1/updates/check"),
    };
    try {
      const { error } = await ask[kind]();
      problem = error?.error ?? "";
      await done();
      now = Date.now();
    } catch {
      problem = "The server cannot be reached.";
    }
    busy = false;
  }
</script>

<div class="actions">
  <button onclick={look} disabled={busy}>{busy ? "Looking …" : "Check again"}</button>
  <small role="status">{checked ? `Looked up ${ago(Math.max(0, Math.round((now - checked) / 1000)))}` : "Not looked up yet"}</small>
</div>
{#if problem}<p class="error" role="alert">{problem}</p>{/if}
