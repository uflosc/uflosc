<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Who gets in to a machine: over open networks, by rules and at web addresses. A question to the plan. And what the machine
     reaches outside. -->
<script lang="ts">
  import { api, type Cloud, type Reach, type Selection, type Vm } from "./api";
  import ConsoleSwitch from "./ConsoleSwitch.svelte";
  import { OUTSIDE, elsewhere, into, nameOf, serviceOf, services, title, wayOut, type Draft } from "./rules";
  import ServicePick from "./ServicePick.svelte";

  let { cloud, vm, done, select }: { cloud: Cloud; vm: Vm; done: () => Promise<void>; select: (selection: Selection) => void } = $props();

  const others = $derived(cloud.vms.filter((other) => other.id !== vm.id));
  const open = $derived(
    cloud.networks.filter((network) => !network.closed && vm.interfaces.some((at) => at.network === network.id)),
  );
  const rules = $derived(into(cloud, vm));
  const out = $derived(wayOut(cloud, vm));
  const through = $derived(cloud.hosts.find((host) => host.id === vm.leaves_through));
  const names = (network: string) =>
    others.filter((other) => other.interfaces.some((at) => at.network === network)).map((other) => other.name);

  let from = $state("");
  let draft = $state<Draft>({ what: "SSH", ports: "" });
  let answer = $state<Reach | null>(null);
  let problem = $state("");
  const service = $derived.by(() => {
    const it = serviceOf(draft);
    if (!it || it.kind === "all") return "";
    if (it.kind === "ping") return "ping";
    return it.from === it.to ? `${it.kind}/${it.from}` : "";
  });

  // Asked again whenever the cloud was read: the answer may be another one by now.
  $effect(() => {
    void cloud;
    if (!from || !service) {
      answer = null;
      return;
    }
    let old = false;
    api.GET("/api/v1/reach", { params: { query: { from, to: vm.id, service } } }).then(
      ({ data, error }) => {
        if (old) return;
        answer = data ?? null;
        problem = error?.error ?? "";
      },
      () => old || ((answer = null), (problem = "The server cannot be reached.")),
    );
    return () => (old = true);
  });

  function because({ why }: Reach) {
    if (why.kind === "open_network") return `both are in ${nameOf(cloud, { kind: "network", id: why.id })}, which is open`;
    if (why.kind === "no_network") return `${nameOf(cloud, { kind: "vm", id: why.vm })} is in no network`;
    if (why.kind === "no_rule") return "no rule allows it";
    if (why.kind === "itself") return "it is the same machine";
    if (why.kind === "outside" || why.kind === "not_outside") return "its network says so";
    const rule = cloud.rules.find(({ id }) => id === why.id);
    return rule ? `the rule ${title(cloud, rule)} allows it` : "a rule allows it";
  }
</script>

<section>
  <h3>Who gets in</h3>
  <ul>
    {#each open as network (network.id)}
      <li>
        <button class="link" onclick={() => select({ kind: "network", id: network.id })}>All of {network.name}</button>
        <small>everything · {names(network.id).join(", ") || "nobody else is in it"}</small>
      </li>
    {/each}
    {#each rules as rule (rule.id)}
      <li>
        <button class="link" onclick={() => select({ kind: "rule", id: rule.id })}>
          {rule.from.kind === "network" ? "All of " : ""}{nameOf(cloud, rule.from)}
        </button>
        <small>{services(rule)}{rule.note ? ` · ${rule.note}` : ""}</small>
      </li>
    {/each}
    {#each vm.ways as way (way.name)}
      <li><span>The internet</span> <small>at {way.name}, port {way.port}</small></li>
    {/each}
    {#each vm.ports as port (`${port.host} ${port.outside}`)}
      <li>
        <span>The internet</span>
        <small>at port {port.outside} of {cloud.hosts.find((host) => host.id === port.host)?.name}, port {port.inside}</small>
      </li>
    {/each}
    {#if !open.length && !rules.length && !vm.ways.length && !vm.ports.length}<li><small>Nobody but its host.</small></li>{/if}
  </ul>
  {#if cloud.me.role !== "viewer" && vm.interfaces.length}
    <button onclick={() => select({ kind: "rule", id: null, to: { kind: "vm", id: vm.id } })}>Let somebody in</button>
  {/if}
  {#if others.length}
    <div class="ask" role="group" aria-label="Ask the plan">
      <label>
        Does it let in …
        <select bind:value={from}>
          <option value="">choose a machine</option>
          {#each others as other (other.id)}<option value={other.id}>{other.name}</option>{/each}
        </select>
      </label>
      <div class="service"><ServicePick bind:draft all={false} /></div>
    </div>
    <div role="status">
      {#if answer}<p><strong class={answer.allowed ? "yes" : "no"}>{answer.allowed ? "Yes" : "No"}</strong>: {because(answer)}.</p>{/if}
      {#if problem}<p class="error">{problem}</p>{/if}
    </div>
  {/if}
</section>

<section>
  <h3>What it reaches outside</h3>
  <p>
    {#if out}
      {OUTSIDE[out.outside]}{out.outside === "all" ? ", also the network its host is in" : ""}, as <button class="link" onclick={() => select({ kind: "network", id: out.id })}>{out.name}</button> says.
      {#if through && out.outside !== "nothing"}
        It leaves through <button class="link" onclick={() => select({ kind: "host", id: through.id })}>{through.name}</button>, and others see the address of that host.
      {/if}
    {:else if elsewhere(cloud, vm)}
      What the computer it runs on reaches: its networks do not count there.
    {:else}
      {OUTSIDE.all}, also the network its host is in: it is in no network of the cloud.
    {/if}
  </p>
</section>

<section>
  <h3>Console</h3>
  <ConsoleSwitch {cloud} {vm} {done} />
</section>

<style>
  ul {
    display: grid;
    gap: 0.4rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    overflow-wrap: anywhere;
  }
  .ask {
    display: grid;
    gap: 0.35rem;
  }
  .service {
    display: flex;
    gap: 0.35rem;
  }
  .yes {
    color: var(--good);
  }
  .no {
    color: var(--bad);
  }
</style>
