<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Starts and stops a machine through the agent on its host, and says what came of it. -->
<script lang="ts">
  import { agentOn, api, madeOf, opens, pending, stateOf, type Cloud, type Vm } from "./api";
  import Build from "./Build.svelte";
  import State from "./State.svelte";
  import { openConsole } from "./terminal/consoles.svelte";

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
      ? "place it on a host."
      : !agent
        ? `its host has no agent yet. ${cloud.me.role === "admin" ? "Select the host and invite one." : "An administrator can invite one."}`
        : !vm.recipe
          ? "choose what it is made from."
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

<div class="power">
  <div class="actions">
    <span role="status"><State state={stateOf(cloud, vm)} says={vm.power && !missing ? said : undefined} /></span>
    {#if opens(cloud, vm.id)}<button onclick={() => openConsole(vm.id)}>Console</button>{/if}
    {#if editable && !missing}
      <button onclick={() => ask(true)} disabled={busy || waiting || made?.phase === "running"}>Start</button>
      <button onclick={() => ask(false)} disabled={busy || waiting || made?.phase !== "running"}>Stop</button>
    {/if}
  </div>
  {#if missing}
    <small>To start it: {missing}</small>
  {:else}
    {#if agent?.online && made?.build}<Build build={made.build} />{/if}
    {#if drifted}
      <p>Asked for was {vm.power?.on ? "running" : "stopped"}. It was changed outside of uflosc, which leaves it so.</p>
    {/if}
    {#if made?.problem && !waiting}<p class="error">{made.problem}</p>{/if}
  {/if}
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}
</div>

<style>
  .power {
    display: grid;
    gap: 0.5rem;
    margin-top: 0.5rem;
  }
  span {
    flex: 1;
  }
</style>
