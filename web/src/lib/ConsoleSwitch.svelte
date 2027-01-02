<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Whether consoles can be opened: that of one machine, or any in the cloud. It counts at once. -->
<script lang="ts">
  import { api, type Cloud, type Vm } from "./api";
  import { person } from "./history";
  import { sentence } from "./messages";

  let { cloud, vm, done }: { cloud: Cloud; vm?: Vm; done: () => Promise<void> } = $props();

  const its = $derived(cloud.consoles.find((one) => one.vm === vm?.id));
  const on = $derived(vm ? !!its?.on : cloud.consoles_on);
  const open = $derived(cloud.consoles.filter(({ by }) => by).length);
  let busy = $state(false);
  let problem = $state("");

  async function turn(box: HTMLInputElement) {
    busy = true;
    const body = { on: box.checked };
    try {
      const { error } = await (vm ? api.PUT("/api/v1/vms/{id}/console", { params: { path: { id: vm.id } }, body }) : api.PUT("/api/v1/consoles", { body }));
      problem = error ? sentence(error.error) : "";
      await done();
    } catch {
      problem = "The server cannot be reached.";
    }
    // As it is, not as it was asked for.
    box.checked = on;
    busy = false;
  }
</script>

<label class="check">
  <input type="checkbox" checked={on} disabled={busy || cloud.me.role !== "admin"} onchange={(event) => turn(event.currentTarget)} />
  <span>
    Administrators may open {vm ? "its console" : "the consoles of machines"}
    <small>Over the serial line. Images of uflosc let them in as root, without a password.</small>
  </span>
</label>
{#if vm && on && !cloud.consoles_on}<small>Not now: consoles are switched off for the whole cloud, on the page Access.</small>
{:else if its?.by}<small>Open now: by {person(its.by)}. Switching it off closes it.</small>
{:else if on && its?.problem}<small>Not now: {its.problem}.</small>
{:else if !vm && open}<small>{open === 1 ? "One is" : `${open} are`} open now. Switching them off closes {open === 1 ? "it" : "them"}.</small>{/if}
{#if problem}<p class="error" role="alert">{problem}</p>{/if}

<style>
  span small {
    display: block;
  }
</style>
