<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel when nothing is selected: machines that joined but are not in the plan, and what changed lately. -->
<script lang="ts">
  import { api, when, type Change, type Cloud, type Guest, type Selection } from "./api";
  import Invite from "./Invite.svelte";
  import { services, title, waiting } from "./rules";

  let {
    cloud,
    done,
    select,
    compare,
  }: {
    cloud: Cloud;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    /** Shows what was changed since a text was applied. */
    compare: () => void;
  } = $props();

  let history = $state<Change[]>([]);
  let problem = $state("");
  const admin = $derived(cloud.me.role === "admin");
  const found = $derived(cloud.guests.filter((guest) => !guest.vm));
  const late = $derived(waiting(cloud));
  const free = $derived(cloud.vms.filter((vm) => !cloud.guests.some((guest) => guest.vm === vm.id)));

  // Read again whenever the cloud was.
  $effect(() => {
    void cloud;
    api.GET("/api/v1/history").then(
      ({ data }) => (history = (data ?? []).filter((change) => change.kind !== "moved").slice(0, 12)),
      () => {},
    );
  });

  async function be(guest: Guest, vm: string) {
    const { error } = await api.PUT("/api/v1/guests/{id}", { params: { path: { id: guest.id } }, body: { vm } });
    problem = error?.error ?? "";
    await done();
  }

  /** Takes a machine that runs already into the plan, as far as its agent describes it. */
  async function adopt(guest: Guest) {
    const system = guest.facts?.system.startsWith("macOS") ? "macos" : "nixos";
    const arch = (["x86_64", "riscv64"] as const).find((known) => known === guest.facts?.arch) ?? "aarch64";
    const name = guest.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^[^a-z]+|-+$/g, "").slice(0, 63);
    const body = { name: name || "found", system, arch, cpus: 2, memory_mib: 2048, disk_gib: 20 } as const;
    const { data, error } = await api.POST("/api/v1/vms", { body });
    problem = error?.error ?? "";
    if (data) {
      await be(guest, data.id);
      await done(data.id);
    }
  }

  async function putOut(guest: Guest) {
    if (!confirm(`Put ${guest.name} out? Its agent needs a new invite to come back.`)) return;
    const { error } = await api.DELETE("/api/v1/guests/{id}", { params: { path: { id: guest.id } } });
    problem = error?.error ?? "";
    await done();
  }

  const said: Record<string, string> = {
    network_set: "network set",
    network_removed: "network removed",
    rule_set: "rule set",
    rule_removed: "rule removed",
    vm_set: "machine set",
    vm_removed: "machine removed",
    record_set: "DNS record set",
    record_removed: "DNS record removed",
    host_set: "host set",
    host_removed: "host removed",
    guest_set: "guest set",
    guest_removed: "guest put out",
    host_agent_set: "a host's agent joined",
    host_agent_removed: "a host's agent put out",
    home_set: "management layer runs on",
  };
</script>

<header><h2>Cloud</h2></header>
<p>
  {cloud.vms.length} machines, {cloud.networks.length} networks, {cloud.hosts.length} hosts,
  {cloud.guests.filter((guest) => guest.online).length} agents online.
</p>

{#if cloud.applied}
  {@const { changes, time_ms } = cloud.applied}
  <section>
    <h3>Text</h3>
    <p>
      Last applied {when(time_ms)}.
      {changes === 0 ? "Nothing was changed since." : changes === 1 ? "1 change since." : `${changes} changes since.`}
    </p>
    {#if changes}<button onclick={compare}>Show what changed</button>{/if}
  </section>
{/if}

<section>
  <h3>Found machines</h3>
  {#each found as guest (guest.id)}
    <div class="found">
      <strong>{guest.name}</strong>
      <small>{guest.facts ? `${guest.facts.system} · ${guest.facts.arch}` : "not heard yet"}</small>
      {#if admin}
        <div class="actions">
          <button onclick={() => adopt(guest)} disabled={!guest.facts}>Add to the plan</button>
          {#if free.length}
            <select aria-label="It is" onchange={(event) => be(guest, event.currentTarget.value)}>
              <option value="">It is …</option>
              {#each free as vm (vm.id)}<option value={vm.id}>{vm.name}</option>{/each}
            </select>
          {/if}
          <button onclick={() => putOut(guest)}>Put out</button>
        </div>
      {/if}
    </div>
  {:else}
    <p>None. A machine whose agent joins without being planned shows up here.</p>
  {/each}
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}
  {#if admin}<Invite available={cloud.agents} />{/if}
</section>

<section>
  <h3>Rules</h3>
  <ul>
    {#each cloud.rules as rule (rule.id)}
      <li>
        <button class="link" onclick={() => select({ kind: "rule", id: rule.id })}>{title(cloud, rule)}</button>
        <small>{services(rule)}</small>
      </li>
    {:else}
      <li><small>None: machines reach each other in open networks only.</small></li>
    {/each}
  </ul>
  {#if cloud.rules.length && late.length}<p><small>Not confirmed yet by {late.join(", ")}.</small></p>{/if}
</section>

<section>
  <h3>Latest changes</h3>
  <ul>
    {#each history as change, at (at)}
      <li>
        <span>{said[change.kind] ?? change.kind}{change.kind.endsWith("_set") && change.kind !== "host_agent_set" ? ` · ${change.what}` : ""}</span>
        <small>{new Date(change.time_ms).toLocaleTimeString([], { timeStyle: "short" })}</small>
      </li>
    {:else}
      <li><small>Nothing yet.</small></li>
    {/each}
  </ul>
</section>

<p><small><a href="/licenses.txt" target="_blank" rel="noopener">Licences</a></small></p>

<style>
  .found {
    display: grid;
    gap: 0.35rem;
    padding: 0.5rem 0;
    border-bottom: 1px solid var(--border);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.25rem 0;
    overflow-wrap: anywhere;
  }
</style>
