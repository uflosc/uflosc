<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page to begin with: what needs somebody, machines that joined but are not in the plan, the plan as a text, what changed lately. -->
<script lang="ts">
  import { api, when, type Change, type Cloud, type Guest, type Selection } from "./api";
  import Invite from "./Invite.svelte";
  import type { Message } from "./messages";
  import Messages from "./Messages.svelte";

  let {
    cloud,
    messages,
    done,
    select,
    compare,
    download,
    upload,
  }: {
    cloud: Cloud;
    messages: Message[];
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    /** Shows what was changed since a text was applied. */
    compare: () => void;
    /** The plan as a text to keep. */
    download: () => void;
    /** Asks for a text to compare the plan with. */
    upload: () => void;
  } = $props();

  let history = $state<Change[]>([]);
  let problem = $state("");
  const admin = $derived(cloud.me.role === "admin");
  const found = $derived(cloud.guests.filter((guest) => !guest.vm));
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

<div class="overview">
  <section class="wide">
    <h2>Needs you</h2>
    <Messages all={messages} {select} />
  </section>

  <section>
    <h2>The cloud</h2>
    <dl>
      <dt>Machines</dt>
      <dd>{cloud.vms.length}</dd>
      <dt>Networks</dt>
      <dd>{cloud.networks.length}</dd>
      <dt>Rules</dt>
      <dd>{cloud.rules.length}</dd>
      <dt>Hosts</dt>
      <dd>{cloud.hosts.length}</dd>
      <dt>Agents online</dt>
      <dd>{cloud.guests.filter((guest) => guest.online).length} in machines, {cloud.host_agents.filter((agent) => agent.online).length} on hosts</dd>
    </dl>
  </section>

  <section>
    <h2>The plan as a text</h2>
    {#if cloud.applied}
      {@const { changes, time_ms } = cloud.applied}
      <p>
        Last applied {when(time_ms)}.
        {changes === 0 ? "Nothing was changed since." : changes === 1 ? "1 change since." : `${changes} changes since.`}
      </p>
    {:else}
      <p>To keep in Git, to compare and to apply.</p>
    {/if}
    <div class="actions">
      {#if cloud.applied?.changes}<button onclick={compare}>Show what changed</button>{/if}
      <button onclick={download}>Download as text</button>
      <button onclick={upload}>Compare with a text</button>
    </div>
    <p><small>A text can also be dropped anywhere on the page. Looking changes nothing.</small></p>
  </section>

  <section>
    <h2>Found machines</h2>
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
    <h2>Latest changes</h2>
    <ul>
      {#each history as change, at (at)}
        <li>
          <span>{said[change.kind] ?? change.kind} · {change.what}</span>
          <small>{change.by_name ? `${change.by_name}, ` : ""}{when(change.time_ms)}</small>
        </li>
      {:else}
        <li><small>Nothing yet.</small></li>
      {/each}
    </ul>
  </section>

  <p class="wide"><small><a href="/licenses.txt" target="_blank" rel="noopener">Licences</a></small></p>
</div>

<style>
  .overview {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(20rem, 100%), 1fr));
    gap: 2rem;
    align-content: start;
    overflow-y: auto;
    padding: 1rem;
  }
  .wide {
    grid-column: 1 / -1;
  }
  section {
    display: grid;
    gap: 0.6rem;
    align-content: start;
    min-width: 0;
  }
  section > :global(button) {
    justify-self: start;
  }
  .found {
    display: grid;
    gap: 0.35rem;
    padding: 0.5rem 0;
    border-bottom: 1px solid var(--border);
  }
  .found:last-of-type {
    border: 0;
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
