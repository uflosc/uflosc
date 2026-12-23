<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Starts and stops a machine through the agent on its host, and says what came of it. -->
<script lang="ts">
  import { agentOn, api, madeOf, pending, type Cloud, type Vm } from "./api";
  import Build from "./Build.svelte";

  let {
    cloud,
    vm,
    editable,
    done,
  }: { cloud: Cloud; vm: Vm; editable: boolean; done: () => Promise<void> } = $props();

  let problem = $state("");
  let busy = $state(false);

  const agent = $derived(agentOn(cloud, vm.host));
  const made = $derived(madeOf(cloud, vm));
  const waiting = $derived(pending(cloud, vm));
  const missing = $derived(
    !vm.host
      ? "Place it on a host first."
      : !agent
        ? "Its host has no agent yet: select the host and invite it."
        : !vm.recipe
          ? "Choose a recipe and save first."
          : "",
  );
  const words = { working: "working", running: "running", stopped: "stopped", missing: "not there" };
  const said = $derived.by(() => {
    if (!vm.power) return "never started";
    if (!agent?.online) return "unknown: its host is offline";
    if (waiting) return made?.doing ?? "waiting for its host";
    return words[made!.phase];
  });
  // Switched on or off elsewhere after the wish came true: shown, not undone.
  const drifted = $derived(
    !!vm.power && !!agent?.online && !waiting && !made?.problem && (made?.phase === "running") !== vm.power.on,
  );

  async function ask(on: boolean) {
    busy = true;
    try {
      const { error } = await api.PUT("/api/v1/vms/{id}/power", { params: { path: { id: vm.id } }, body: { on } });
      problem = error?.error ?? "";
      await done();
    } catch {
      problem = "The server cannot be reached.";
    }
    busy = false;
  }
</script>

<section>
  <h3>Power</h3>
  {#if missing}
    <p>{missing}</p>
  {:else}
    <p role="status">State: {said}</p>
    {#if agent?.online && made?.build}<Build build={made.build} />{/if}
    {#if drifted}
      <p>Asked for was {vm.power?.on ? "running" : "stopped"}. It was changed outside of uflosc, which leaves it so.</p>
    {/if}
    {#if made?.problem && !waiting}<p class="error">{made.problem}</p>{/if}
    {#if editable}
      <div class="actions">
        <button onclick={() => ask(true)} disabled={busy || waiting || made?.phase === "running"}>Start</button>
        <button onclick={() => ask(false)} disabled={busy || waiting || made?.phase !== "running"}>Stop</button>
      </div>
    {/if}
  {/if}
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}
</section>
