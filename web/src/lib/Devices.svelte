<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page with the devices people get in with: whether they can, which there are and where each gets. -->
<script lang="ts">
  import type { Cloud, Selection } from "./api";
  import Fact from "./Fact.svelte";
  import Icon from "./Icon.svelte";
  import State from "./State.svelte";
  import Table, { type Column } from "./Table.svelte";
  import { entering, gets } from "./vpn";
  import { hostName } from "./zones";

  let { cloud, selection, select }: { cloud: Cloud; selection: Selection; select: (selection: Selection, open: boolean) => void } = $props();

  type Device = Cloud["devices"][number];
  const admin = $derived(cloud.me.role === "admin");
  const vpn = $derived(cloud.vpn);
  const out = $derived(vpn?.still_in ?? []);
  const reach = (device: Device) => gets(cloud, device.id).join(", ");
</script>

<div class="devices">
  {#if vpn}
    <button class="way" class:on={selection?.kind === "vpn"} onclick={() => select({ kind: "vpn", id: vpn.name }, true)}>
      <strong>{vpn.name}</strong>
      <State {...entering(vpn)} />
      <small>through {hostName(cloud, vpn.host)}</small>
    </button>
    {#if out.length}
      <div role="status">
        <Fact state="working" title="{out.join(', ')} may still get in">
          <small>{hostName(cloud, vpn.host)} has not confirmed yet that it let go of {out.length === 1 ? "it" : "them"}. That takes some twenty seconds, and longer while nobody hears from that host.</small>
        </Fact>
      </div>
    {/if}
    <Table
      name="device"
      label="Devices"
      rows={cloud.devices}
      columns={[
        { key: "name", label: "Name", value: (device) => device.name },
        { key: "gets", label: "Gets to", value: reach, stays: true },
        { key: "address", label: "Address", value: (device) => device.address },
      ] satisfies Column<Device>[]}
      sub={(device) => device.address}
      selected={selection?.kind === "device" ? selection.id : null}
      select={(id, open) => select({ kind: "device", id }, open)}
      empty="No device yet. Each gets a key of its own, and can be removed by itself when it is lost."
    />
  {:else}
    <section>
      <h2>The designer from everywhere, for your devices only</h2>
      <p>Laptops and phones link themselves to your gateway with WireGuard and find the designer there under a name of its own. To everybody else that name leads nowhere.</p>
      {#if !cloud.vpn_offered}
        <p>
          It needs a login first: without one, every device could change everything.
          <a class="link" href="https://uflosc.dev/server.html#with-kernoid" target="_blank" rel="noopener noreferrer">How to set it up<Icon sign="outside" /><span class="unseen">opens in a new tab</span></a>
        </p>
      {:else if admin}
        <button class="main" onclick={() => select({ kind: "vpn", id: null }, true)}>Set up the VPN</button>
      {:else}
        <p>It is not set up yet. An administrator does that.</p>
      {/if}
    </section>
  {/if}
</div>

<style>
  .devices {
    display: grid;
    gap: 1rem;
    align-content: start;
    min-width: 0;
    overflow-y: auto;
    padding: 1rem;
    container-type: inline-size;
  }
  .way {
    display: flex;
    flex-wrap: wrap;
    gap: 0.2rem 1rem;
    align-items: center;
    padding: 0.6rem 0.8rem;
    text-align: start;
  }
  .way strong {
    overflow-wrap: anywhere;
  }
  .on {
    border-color: var(--accent);
    background: var(--tint);
  }
  section {
    display: grid;
    gap: 0.7rem;
    justify-items: start;
    max-width: 46rem;
  }
  h2,
  section p {
    margin: 0;
  }
  a {
    display: inline-flex;
    gap: 0.3rem;
    align-items: center;
  }
  a :global(.icon) {
    width: 0.95em;
    height: 0.95em;
  }
</style>
