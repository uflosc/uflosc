<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How a device that was let in just now is set up, with the private key only this page has. Shown once. -->
<script lang="ts">
  import { api } from "./api";
  import type { components } from "./api-types";
  import Copy from "./Copy.svelte";
  import type { Enrolled } from "./enrolled.svelte";
  import Modal from "./Modal.svelte";
  import { sentence } from "./messages";
  import Qr from "./Qr.svelte";
  import { SYSTEMS, filled } from "./vpn";

  let { id, name, secret, close }: Enrolled & { close: () => void } = $props();

  type System = keyof typeof SYSTEMS;
  const uid = $props.id();
  let setup = $state.raw<components["schemas"]["DeviceSetup"] | null>(null);
  let problem = $state("");
  let system = $state<System>("phone");
  const its = $derived(setup?.systems.find((one) => one.system === system));
  const text = $derived(its ? filled(its.configuration, secret) : "");

  async function ask() {
    problem = "";
    try {
      const { data, error } = await api.GET("/api/v1/devices/{id}/setup", { params: { path: { id } } });
      setup = data ?? null;
      problem = error ? sentence(error.error) : "";
    } catch {
      problem = "The server cannot be reached.";
    }
  }
  $effect(() => void ask());

  function save() {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([text], { type: "application/octet-stream" }));
    link.download = "uflosc.conf";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
  }
</script>

<svelte:window onbeforeunload={(event) => event.preventDefault()} />

<Modal title="Set up {name}" {close} firm>
  <p class="once"><strong>This is shown only now.</strong> The private key in it was made in this browser, and uflosc does not have it. If it gets lost, remove the device and add it again.</p>
  <fieldset>
    <legend class="unseen">What it runs on</legend>
    {#each Object.entries(SYSTEMS) as [one, label] (one)}
      <label class:on={system === one}><input class="unseen" type="radio" name="{uid}-system" value={one} bind:group={system} />{label}</label>
    {/each}
  </fieldset>
  {#if problem}
    <p class="error" role="alert">{problem}</p>
    <div><button onclick={ask}>Try again</button></div>
  {:else if its && !text}
    <p class="error" role="alert">The server sent a configuration this page cannot fill in. Remove the device, and bring uflosc up to date.</p>
  {:else if its && setup}
    <ol>
      {#if system === "phone"}
        <li>
          Install the app WireGuard, add a tunnel there and scan this.
          <Qr {text} what="The configuration of {name} as a QR code" />
          <small>While it is on, the phone asks your gateway for all names. Everything else goes past it.</small>
        </li>
      {:else if system === "linux"}
        <li>
          Save this as <code>/etc/wireguard/uflosc.conf</code>, for root alone.
          <div><button onclick={save}>Save the file</button></div>
        </li>
        <li>Switch it on. It needs systemd-resolved.<Copy text="sudo wg-quick up uflosc" what="the command" /></li>
      {:else}
        <li>
          Install the app WireGuard and import this file there.
          <div><button onclick={save}>Save the file</button></div>
        </li>
      {/if}
      {#if its.command}
        <li>
          Run this once, {system === "mac" ? "in the terminal" : "in PowerShell as an administrator"}. Then only the name of the designer is asked for at your gateway.
          <Copy text={its.command} what="the command" />
        </li>
      {/if}
      <li>{system === "linux" ? "Open" : "Switch the tunnel on, open"} <strong>{setup.url}</strong> and sign in.</li>
    </ol>
    <details>
      <summary>The configuration as a text</summary>
      <Copy {text} what="the configuration" />
      {#if system === "phone"}<div class="file"><button onclick={save}>Save it as a file</button></div>{/if}
    </details>
    {#if system === "mac" || system === "windows"}<small>Delete the file once it is imported: whoever has it gets in as this device.</small>{/if}
  {:else}
    <p>Loading …</p>
  {/if}
  <div class="actions"><button class="main" onclick={close}>It is set up</button></div>
</Modal>

<style>
  .once {
    margin: 0.7rem 0 1rem;
  }
  fieldset {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    margin: 0 0 1rem;
    padding: 0;
    border: 0;
  }
  label {
    padding: 0.35rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: 4px;
    cursor: pointer;
  }
  .on {
    border-color: var(--accent);
    background: var(--tint);
    font-weight: 600;
  }
  label:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  ol {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.9rem;
    margin: 0 0 1rem;
    padding-left: 1.3rem;
  }
  li {
    line-height: 1.5;
  }
  .file,
  li > :global(*) {
    margin-top: 0.45rem;
  }
  li > :global(strong),
  li > code {
    margin: 0;
    overflow-wrap: anywhere;
  }
  li small {
    display: block;
  }
  summary {
    margin-bottom: 0.45rem;
    cursor: pointer;
  }
  .actions {
    justify-content: end;
    margin-top: 1rem;
  }
</style>
