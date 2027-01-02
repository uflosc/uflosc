<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The side panel of one host, as it is or a new one: what it is, how the others reach it, and its agent. Made anew for every
     selection. -->
<script lang="ts">
  import { untrack } from "svelte";
  import Announcements from "./Announcements.svelte";
  import { ARCHS, api, when, type Cloud, type Host, type Selection } from "./api";
  import { Form, toWrong } from "./drafts.svelte";
  import Fact from "./Fact.svelte";
  import Field from "./Field.svelte";
  import Foot from "./Foot.svelte";
  import HostAgent from "./HostAgent.svelte";
  import { misnamed } from "./machine";
  import { sentence } from "./messages";
  import More from "./More.svelte";
  import Tabs from "./Tabs.svelte";
  import { addressesOf, match } from "./zones";

  let {
    cloud,
    id,
    done,
    select,
    close,
  }: {
    cloud: Cloud;
    id: string | null;
    done: (created?: string) => Promise<void>;
    select: (selection: Selection) => void;
    close: () => void;
  } = $props();

  const uid = $props.id();
  let element = $state<HTMLFormElement>();
  let tab = $state("settings");
  let tried = $state(false);
  const editable = $derived(cloud.me.role === "admin");
  const planned = $derived(cloud.hosts.find((host) => host.id === id));

  const draftOf = (host?: Host) => ({
    name: host?.name ?? "",
    system: host?.system ?? "linux",
    arch: host?.arch ?? "x86_64",
    driver: host?.driver ?? "hypervisor",
    endpoint: host?.link?.endpoint ?? "",
    ipv6: host?.ipv6 ?? "",
    key: host?.link?.key ?? "",
    changing: !!host?.changing,
    service: host?.changing?.asks ?? "",
  });
  const form = new Form(
    () => planned?.name ?? "the new host",
    () => planned && draftOf(planned),
    draftOf,
    save,
    () => cloud.revisions[id ?? ""],
  );
  const draft = $derived(form.draft);
  const unnamed = $derived(tried ? misnamed(draft.name.trim(), cloud.hosts.filter((host) => host.id !== id), "host") : "");
  // Others go to a gateway; without an address nobody finds it.
  const nowhere = $derived(tried && draft.driver === "gateway" && !draft.endpoint.trim() ? "A gateway needs the address the others reach it at." : "");
  const linked = $derived(draft.driver !== "omaflake");

  const now = $derived(cloud.changing.find((one) => one.host === id));
  const FOUND = { card: "Its own network card says so", host: "Another host hears it from there", service: "The service says so" };
  const fetches = $derived(cloud.copies.filter(({ hosts }) => hosts.some(({ host }) => host === id)).map(({ zone }) => zone));
  const DRIVERS: Record<Host["driver"], string> = {
    hypervisor: "Linux with KVM runs them, and uflosc builds their networks.",
    omaflake: "omaflake runs them there, on Linux or macOS. They link themselves to their networks.",
    gateway: "No machines: it connects hosts that do not reach each other, and takes requests from outside.",
  };

  async function save(): Promise<boolean> {
    tried = true;
    const { key, service, ...rest } = draft;
    const open = linked && !!draft.endpoint.trim();
    const body = {
      ...rest,
      name: draft.name.trim(),
      link_key: key,
      ipv6: open ? draft.ipv6 : null,
      changing: open && draft.changing,
      address_service: service,
      // They are written on the page Domains, and stay as they are, whatever became of them since.
      zones: planned?.zones ?? [],
    };
    const params = { path: { id: id ?? "" }, header: match(form.revision) };
    const answer =
      !unnamed &&
      !nowhere &&
      (await form.attempt(() => (id ? api.PUT("/api/v1/hosts/{id}", { params, body }) : api.POST("/api/v1/hosts", { body }))));
    if (!answer) {
      tab = "settings";
      await toWrong(element);
      return false;
    }
    form.settle();
    tried = false;
    await done(id ? undefined : answer.data?.id);
    return true;
  }

  async function remove() {
    if (!id || !confirm(`Remove the host ${planned?.name} from the plan?`)) return;
    const params = { path: { id }, header: match(form.revision) };
    if (!(await form.attempt(() => api.DELETE("/api/v1/hosts/{id}", { params })))) return;
    close();
    await done();
  }

  // Only one whose address changes has something to tell.
  const providers = $derived<[string, string, number, boolean]>([
    "providers",
    "Providers",
    cloud.announcements.filter(({ host }) => host === id).length,
    cloud.announcements.some(({ host, problem }) => host === id && problem),
  ]);

  $effect(() => {
    if (tab === "providers" && !planned?.changing) tab = "settings";
  });

  const undo = () => (form.undo(), (tried = false));
  const first = (node: HTMLElement) => {
    if (untrack(() => !id)) node.querySelector("input")?.focus();
  };
</script>

<header>
  <h2 class:name={id}>{planned?.name ?? "New host"}</h2>
  <button class="plain" onclick={close} aria-label="Close">×</button>
</header>

{#if planned}
  <div class="sides">
    <Tabs id={uid} label="About {planned.name}" tabs={[["settings", "Settings"], ...(planned.changing ? [providers] : []), ["agent", "Agent"]]} bind:value={tab} />
  </div>
{/if}

<div id="{uid}-settings" role={planned && "tabpanel"} aria-labelledby={planned && `${uid}-settings-tab`} hidden={tab !== "settings"}>
  <form id="{uid}-form" bind:this={element} novalidate onsubmit={(event) => (event.preventDefault(), save())}>
    <fieldset class:reading={!editable} disabled={!editable || form.busy}>
      <div {@attach first}>
        <Field label="Name" error={unnamed || form.at("name")}>
          {#snippet children(at)}
            <input {...at} bind:value={draft.name} maxlength="63" spellcheck="false" autocapitalize="off" placeholder="server-one" />
          {/snippet}
        </Field>
      </div>
      <Field label="What it does" error={form.at("driver")} hint={DRIVERS[draft.driver]}>
        {#snippet children(at)}
          <select {...at} bind:value={draft.driver}>
            <option value="hypervisor">Runs machines, as the hypervisor</option>
            <option value="omaflake">Runs machines with omaflake</option>
            <option value="gateway">Gateway between hosts</option>
          </select>
        {/snippet}
      </Field>
      <div class="two">
        <Field label="System" error={form.at("system")}>
          {#snippet children(at)}
            <select {...at} bind:value={draft.system} onchange={() => draft.system === "macos" && (draft.arch = "aarch64")}>
              <option value="linux">Linux</option>
              <option value="macos">macOS</option>
            </select>
          {/snippet}
        </Field>
        <Field label="Architecture" error={form.at("arch")}>
          {#snippet children(at)}
            <select {...at} bind:value={draft.arch} disabled={draft.system === "macos"}>
              {#each ARCHS as arch (arch)}<option value={arch}>{arch}</option>{/each}
            </select>
          {/snippet}
        </Field>
      </div>
      {#if linked}
        <Field
          label="Reached from everywhere at"
          error={nowhere || form.at("endpoint")}
          hint={draft.driver === "gateway" ? "Its address on the internet, with a port." : "Empty for a host behind a router: then it goes to the others through a gateway."}
        >
          {#snippet children(at)}
            <input {...at} bind:value={draft.endpoint} maxlength="260" spellcheck="false" autocapitalize="off" placeholder="203.0.113.7:51820" />
          {/snippet}
        </Field>
      {/if}
    </fieldset>

    {#if linked}
      <fieldset class="parts" class:reading={!editable} disabled={!editable || form.busy}>
        {#if draft.endpoint.trim()}
          <More title="Address of IPv6" says={draft.ipv6 || "none"} wrong={!!form.at("ipv6")}>
            <Field label="Address" error={form.at("ipv6")} hint="For web addresses and DNS. Everybody has to reach it there: many ask this one first.">
              {#snippet children(at)}
                <input {...at} bind:value={draft.ipv6} maxlength="45" spellcheck="false" autocapitalize="off" placeholder="2a01:db8::7" />
              {/snippet}
            </Field>
          </More>
          <More
            title="Changing address"
            says={!draft.changing ? "it stays" : now ? `${now.by ? "now" : "last"} ${addressesOf(cloud, planned).join(", ") || "not known"}` : "uflosc follows it"}
            open={!!now?.problem}
            wrong={!!form.at("address_service")}
          >
            <label class="check">
              <input type="checkbox" bind:checked={draft.changing} />
              <span>Its address changes by itself <small>As most at home do. The one above is where it is at first; uflosc follows it from there.</small></span>
            </label>
            {#if now && draft.changing}
              <Fact state={now.problem ? "problem" : now.by ? "online" : "planned"} title="{now.by ? 'Now' : 'Last known'} at {addressesOf(cloud, planned).join(' and ') || 'an unknown address'}">
                {#if now.problem}<p class="error">{sentence(now.problem)}</p>{/if}
                {#if now.by}<small>{FOUND[now.by]}{now.changed_ms ? `, since ${when(now.changed_ms)}` : ""}.</small>{/if}
              </Fact>
            {/if}
            {#if draft.changing}
              <Field
                label="Service that tells it its address"
                error={form.at("address_service")}
                hint="Only if it is behind a router and no other host hears it from outside. It answers with the address of who asks, and whoever runs it learns yours."
              >
                {#snippet children(at)}
                  <input {...at} bind:value={draft.service} maxlength="255" spellcheck="false" autocapitalize="off" placeholder="https://address.example.net/" />
                {/snippet}
              </Field>
            {/if}
          </More>
        {/if}
        <More title="Key of its link" says={draft.key ? "known" : "its agent says it"} wrong={!!form.at("link_key")}>
          <Field
            label="Public key"
            error={form.at("link_key")}
            hint="Only needed before the invite, if the host cannot reach this management layer directly. “uflosc-host key” shows it there."
          >
            {#snippet children(at)}<input {...at} bind:value={draft.key} maxlength="44" spellcheck="false" autocapitalize="off" />{/snippet}
          </Field>
          {#if planned?.link}<small>Its address among the hosts: {planned.link.address}</small>{/if}
        </More>
      </fieldset>
    {/if}
  </form>

  {#if planned?.link?.endpoint}
    <dl>
      <dt>Zones</dt>
      <dd>
        {#each [...planned.zones, ...fetches] as zone, at (zone)}{at ? ", " : ""}<button class="link" onclick={() => select({ kind: "zone", id: zone })}>{zone}</button
          >{:else}none, <a class="link" href="#domains">add one</a> under Domains{/each}
      </dd>
    </dl>
  {/if}
</div>

{#if planned?.changing}
  <!-- Hidden, not gone: what is typed there stays. -->
  <div id="{uid}-providers" class="providers" role="tabpanel" aria-labelledby="{uid}-providers-tab" hidden={tab !== "providers"}>
    <Announcements {cloud} host={planned.id} {done} reveal={() => (tab = "providers")} />
  </div>
{/if}
{#if id}
  <div id="{uid}-agent" class="agent" role="tabpanel" aria-labelledby="{uid}-agent-tab" hidden={tab !== "agent"}>
    <HostAgent {cloud} host={id} {done} />
  </div>
{/if}

{#if editable && tab !== "providers"}
  <Foot
    form="{uid}-form"
    fresh={!id}
    changed={form.changed}
    busy={form.busy}
    problem={unnamed || nowhere ? "" : form.besides("name", "driver", "system", "arch", ...(linked ? ["endpoint", "ipv6", "address_service", "link_key"] : []))}
    {undo}
    {remove}
    cancel={() => (undo(), close())}
  />
{/if}

<style>
  .sides {
    margin: 0.8rem -1rem 0;
    padding: 0 1rem;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* Its name, as it was given. */
  h2.name::first-letter {
    text-transform: none;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(8rem, 1fr));
    gap: 0.6rem;
  }
  .parts {
    gap: 0;
    margin-top: 1.1rem;
    padding-bottom: 0.4rem;
  }
  dl {
    margin-bottom: 1.1rem;
  }
  dd {
    overflow-wrap: anywhere;
  }
  dd button {
    display: inline;
  }
  /* As high as there is room, so that the buttons of a form stand at the bottom. */
  .providers:not([hidden]) {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1rem;
    padding-top: 1rem;
  }
  .agent > :global(section:first-child) {
    margin-top: 1rem;
    padding-top: 0;
    border-top: 0;
  }
</style>
