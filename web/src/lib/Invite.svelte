<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Makes an invite: the line that lets one agent join – in a machine or on a host –, shown once. -->
<script lang="ts">
  import { api } from "./api";

  let {
    vm = null,
    host = null,
    available,
    again = false,
  }: { vm?: string | null; host?: string | null; available: boolean; again?: boolean } = $props();

  let invite = $state<{ invite: string; until_ms: number } | null>(null);
  let problem = $state("");
  let copied = $state(false);

  async function make() {
    copied = false;
    const { data, error } = await api.POST("/api/v1/invites", { body: { vm, host } });
    invite = data ?? null;
    problem = error?.error ?? "";
  }

  async function copy() {
    await navigator.clipboard.writeText(invite!.invite);
    copied = true;
  }
</script>

{#if !available}
  <p>Agents cannot join yet: start uflosc with <code>--agents &lt;address&gt;</code>, an address the machines reach.</p>
{:else if invite}
  <label>
    {host
      ? "Paste this into “uflosc-join” there (hypervisor or gateway); with omaflake into “uflosc-host join”, then start “uflosc-host run”"
      : "Paste this into the settings of the VM in omaflake, module “uflosc machine”"}
    <textarea readonly rows="4" onfocus={(event) => event.currentTarget.select()}>{invite.invite}</textarea>
  </label>
  <div class="actions">
    <button class="main" onclick={copy}>{copied ? "Copied" : "Copy"}</button>
    <small>For one {host ? "host" : "machine"}, until {new Date(invite.until_ms).toLocaleTimeString([], { timeStyle: "short" })}</small>
  </div>
{:else}
  <button onclick={make}>{!vm && !host ? "Invite a machine" : again ? "Invite another in its place" : "Invite its agent"}</button>
{/if}
{#if problem}<p class="error" role="alert">{problem}</p>{/if}
