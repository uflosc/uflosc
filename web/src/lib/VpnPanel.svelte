<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of the way in for devices: what the designer is called for them, and the host they link themselves to. -->
<script lang="ts">
  import { api, when, type Cloud } from "./api";
  import { Form, toWrong } from "./drafts.svelte";
  import Fact from "./Fact.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import { sentence } from "./messages";
  import { entering, lacking } from "./vpn";
  import { certified, gates, tidy } from "./zones";

  let {
    cloud,
    done,
    close,
  }: { cloud: Cloud; done: (created?: string) => Promise<void>; close: () => void } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  const admin = $derived(cloud.me.role === "admin");
  const vpn = $derived(cloud.vpn);
  const able = $derived(gates(cloud));
  const form = new Form(
    () => "the VPN",
    () => (vpn ? { name: vpn.name, host: vpn.host } : undefined),
    () => ({ name: cloud.zones[0] ? `cloud.${cloud.zones[0].name}` : "", host: gates(cloud)[0]?.id ?? "" }),
    save,
  );
  const draft = $derived(form.draft);

  async function save(): Promise<boolean> {
    const body = { name: tidy(draft.name), host: draft.host };
    if (!(await form.attempt(() => api.PUT("/api/v1/vpn", { body })))) {
      await toWrong(element);
      return false;
    }
    form.settle();
    await done(body.name);
    return true;
  }

  async function remove() {
    if (!confirm("Switch the VPN off? The designer is then reached as before it.")) return;
    if (!(await form.attempt(() => api.DELETE("/api/v1/vpn")))) return;
    close();
    await done();
  }
</script>

<header>
  <h2>VPN for devices</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if !vpn && (!cloud.zones.length || !able.length)}
  <p class="none">
    The designer gets a name in one of your zones, and devices link themselves to a host with an address everybody reaches.
    {#if !able.length}Give a host such an address first, under <a href="#hosts">Hosts</a>.{:else}Add a zone under <a href="#domains">Domains</a> first.{/if}
  </p>
{:else}
  <div class="parts">
    {#if vpn}
      <Fact state={entering(vpn).state} title={vpn.lacks ? "Nobody gets in yet" : vpn.certificate ? "Devices get in" : "Waits for its certificate"}>
        {#if vpn.lacks}
          <p>{lacking(cloud, vpn)}</p>
        {:else if vpn.certificate}
          <p>Certificate from {vpn.certificate.issuer}, good until {when(vpn.certificate.not_after_ms)}{certified(vpn).says === "ran out" ? ": it ran out" : ""}.</p>
        {/if}
        {#if vpn.problem}<p class="error">{sentence(vpn.problem.text)}</p>{/if}
      </Fact>
    {:else}
      <p>Laptops and phones get to the designer from everywhere, and nobody else does. Its name is in the public lists of certificates, but leads nowhere outside the VPN.</p>
    {/if}
    <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
      <fieldset class:reading={!admin} disabled={!admin || form.busy}>
        <Field label="Name of the designer" error={form.at("name")} hint="In a zone that is managed here. It gets a certificate by itself.">
          {#snippet children(at)}
            <input {...at} bind:value={draft.name} maxlength="253" spellcheck="false" autocapitalize="off" />
          {/snippet}
        </Field>
        <Field
          label="Devices link themselves to"
          error={form.at("host")}
          hint={cloud.devices.length ? "It is in the configuration of every device: another one only once all devices are removed." : undefined}
        >
          {#snippet children(at)}
            <select {...at} bind:value={draft.host} disabled={!admin || form.busy || !!cloud.devices.length}>
              {#each able as host (host.id)}<option value={host.id}>{host.name}</option>{/each}
            </select>
          {/snippet}
        </Field>
      </fieldset>
    </form>
    {#if admin}
      <p><small>To sign in there, the login needs <code>https://{tidy(draft.name) || "…"}/auth/callback</code> as a redirect address, here in the configuration and where you sign in. Keep the one of this computer as well: it is the way in when the VPN does not work.</small></p>
    {/if}
  </div>
  {#if admin}
    <Foot
      form="{uid}-form"
      fresh={!vpn}
      add="Set up"
      changed={form.changed}
      busy={form.busy}
      problem={form.besides("name", "host")}
      undo={() => form.undo()}
      {remove}
      cancel={() => (form.undo(), close())}
    />
  {/if}
{/if}

<style>
  .parts {
    display: grid;
    gap: 1.1rem;
    margin-top: 1rem;
    padding-bottom: 1rem;
  }
  .parts > p,
  .none {
    margin: 0;
  }
  .none {
    margin-top: 1rem;
  }
  fieldset {
    gap: 1.1rem;
    margin: 0;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
