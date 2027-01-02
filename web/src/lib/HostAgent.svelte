<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The agent on a host: whether it is there, what it says, and machines it made that are not in the plan any more. -->
<script lang="ts">
  import { agentOn, api, type Cloud } from "./api";
  import Invite from "./Invite.svelte";

  let { cloud, host, done }: { cloud: Cloud; host: string; done: () => Promise<void> } = $props();

  let problem = $state("");
  const admin = $derived(cloud.me.role === "admin");
  const agent = $derived(agentOn(cloud, host));
  const gib = (mib: number) => Math.round(mib / 1024);
  const size = $derived.by(() => {
    const { cpus, memory_mib, disk_free_gib } = agent?.facts ?? {};
    return [cpus && `${cpus} CPUs`, memory_mib && `${gib(memory_mib)} GiB of memory`, disk_free_gib != null && `${disk_free_gib} GiB of disk free`].filter(Boolean);
  });
  const left = $derived((agent?.machines ?? []).filter((machine) => !cloud.vms.some((vm) => vm.id === machine.id)));

  async function putOut() {
    if (!confirm("Put this agent out? It needs a new invite to come back. What runs on the host keeps running.")) return;
    const { error } = await api.DELETE("/api/v1/hosts/{id}/agent", { params: { path: { id: host } } });
    problem = error?.error ?? "";
    await done();
  }
</script>

<section>
  {#if agent}
    <dl>
      <dt>State</dt>
      <dd>{agent.online ? "online" : "offline"}</dd>
      {#if agent.facts}
        <dt>System</dt>
        <dd>{agent.facts.machine.system} · {agent.facts.machine.arch}</dd>
        {#if size.length}
          <dt>Size</dt>
          <dd>{size.join(", ")}</dd>
        {/if}
        <dt>Runs with</dt>
        <dd>{agent.facts.driver ?? "nothing"}</dd>
        <dt>Recipes</dt>
        <dd>{agent.facts.recipes.length}</dd>
        <dt>Rules</dt>
        <dd>
          {#if agent.ruled}in force{:else if agent.ruled === false}{agent.facts.rules
              ? "older ones in force, the new ones not confirmed yet"
              : "not confirmed yet: an agent from before does not enforce any"}{:else}not enforced here; for machines that link themselves,
            the host they go to does{/if}
        </dd>
      {/if}
    </dl>
    {#if agent.facts?.problem}<p class="error">{agent.facts.problem}</p>{/if}
    {#if left.length}
      <p>
        Not in the plan any more, still on the host:
        {left.map((machine) => `${machine.name} (${machine.phase})`).join(", ")}.
      </p>
    {/if}
  {:else}
    <p>No agent has joined here yet. With one, uflosc makes, starts and stops machines on this host.</p>
  {/if}
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}
  {#if admin}
    <Invite {host} available={cloud.agents} again={!!agent} />
    {#if agent}<div class="actions"><button onclick={putOut}>Put out</button></div>{/if}
  {/if}
</section>
