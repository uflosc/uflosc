<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The records of DNS in one zone of a host: what somebody wrote, and the web addresses that are in it by themselves. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Cloud, type RecordData } from "./api";
  import { hold } from "./drafts.svelte";

  let { cloud, zone, done }: { cloud: Cloud; zone: string; done: () => Promise<void> } = $props();

  type Type = RecordData["type"];
  const TYPES: { [type in Type]: string } = {
    MX: "MX – takes the mail",
    TXT: "TXT – a text: SPF, DKIM, a proof",
    A: "A – an address of IPv4",
    AAAA: "AAAA – an address of IPv6",
    CNAME: "CNAME – another name for it",
    SRV: "SRV – where a service is",
    CAA: "CAA – who may make certificates",
    TLSA: "TLSA – which certificate a server has (DANE)",
    NS: "NS – another name server answers",
  };

  const editable = untrack(() => cloud.me.role === "admin");
  const inside = (name: string) => name === zone || name.endsWith(`.${zone}`);
  const short = (name: string) => (name === zone ? "@" : name.slice(0, -zone.length - 1));
  const records = $derived(
    cloud.records.filter((record) => inside(record.name)).sort((a, b) => short(a.name).localeCompare(short(b.name)) || a.data.type.localeCompare(b.data.type)),
  );
  const ways = $derived(cloud.vms.flatMap((vm) => vm.ways.filter((way) => inside(way.name)).map((way) => ({ name: way.name, vm: vm.name }))));

  const answered = $derived(cloud.zones.find((one) => one.name === zone));
  const servers = $derived(answered?.servers ?? []);
  const hostName = (id: string) => cloud.hosts.find((host) => host.id === id)?.name ?? id;
  // Before every one of them signs, the domain above must not say that they do.
  const unsigned = $derived([...new Set(servers.filter((server) => !server.signed).map((server) => hostName(server.host)))]);
  const hosts = $derived([...new Set(servers.map((server) => server.host))]);

  const empty = () => ({
    id: "",
    name: "",
    type: "MX" as Type,
    to: "",
    preference: 10,
    priority: 0,
    weight: 0,
    port: 443,
    tag: "issue" as "issue" | "issuewild" | "iodef",
  });
  let draft = $state(empty());
  let kept = $state(JSON.stringify(empty()));
  const begin = (next: ReturnType<typeof empty>) => {
    draft = next;
    kept = JSON.stringify(next);
    problem = "";
  };
  $effect(() =>
    hold({
      name: () => (draft.id ? `the record ${draft.name}` : `the new record in ${zone}`),
      changed: () => JSON.stringify(draft) !== kept,
      save,
      undo: () => begin(JSON.parse(kept)),
    }),
  );
  let problem = $state("");
  let busy = $state(false);

  function says(data: RecordData): string {
    switch (data.type) {
      case "A":
      case "AAAA":
        return data.address;
      case "CNAME":
        return data.target;
      case "MX":
        return `${data.preference} ${data.server}`;
      case "TXT":
        return data.text;
      case "SRV":
        return `${data.priority} ${data.weight} ${data.port} ${data.target}`;
      case "CAA":
        return `${data.tag} ${data.value}`;
      case "TLSA":
        return `${data.usage} ${data.selector} ${data.matching} ${data.digest}`;
      case "NS":
        return data.server;
    }
  }

  /** What is typed, or nothing if it cannot be read. */
  function data(): RecordData | undefined {
    const to = draft.to.trim();
    switch (draft.type) {
      case "A":
      case "AAAA":
        return { type: draft.type, address: to };
      case "CNAME":
        return { type: "CNAME", target: to };
      case "MX":
        return { type: "MX", preference: draft.preference, server: to };
      case "TXT":
        return { type: "TXT", text: to };
      case "SRV":
        return { type: "SRV", priority: draft.priority, weight: draft.weight, port: draft.port, target: to };
      case "CAA":
        return { type: "CAA", tag: draft.tag, value: to };
      case "TLSA": {
        const [, usage, selector, matching, digest] = /^(\d)\s+(\d)\s+(\d)\s+([\da-f\s]+)$/i.exec(to) ?? [];
        if (!digest) return;
        return { type: "TLSA", usage: Number(usage), selector: Number(selector), matching: Number(matching), digest };
      }
      case "NS":
        return { type: "NS", server: to };
    }
  }

  function edit(record: Cloud["records"][number]) {
    const { data } = record;
    const to = "address" in data ? data.address : "target" in data ? data.target : "server" in data ? data.server : "text" in data ? data.text : "value" in data ? data.value : says(data);
    begin({ ...empty(), ...data, id: record.id, name: short(record.name), to });
  }

  async function attempt(action: () => Promise<{ error?: { error: string } | undefined; response: Response }>) {
    busy = true;
    problem = "";
    try {
      const answer = await action();
      if (answer.response.ok) {
        begin(empty());
        await done();
      } else problem = answer.error?.error ?? `The server answered ${answer.response.status}.`;
    } catch {
      problem = "The server cannot be reached.";
    }
    busy = false;
    return !problem;
  }

  async function save(): Promise<boolean> {
    // Short, as in a zone, or whole: with the zone at the end it is the whole one already.
    const typed = draft.name.trim().replace(/\.$/, "").toLowerCase();
    const name = typed === "" || typed === "@" ? zone : inside(typed) ? typed : `${typed}.${zone}`;
    const said = data();
    if (!said) {
      problem = "Three numbers and a digest in hexadecimal are needed, such as 3 1 1 and 64 digits.";
      return false;
    }
    const body = { name, data: said };
    const { id } = draft;
    return attempt(() => (id ? api.PUT("/api/v1/records/{id}", { params: { path: { id } }, body }) : api.POST("/api/v1/records", { body })));
  }

  function remove() {
    const { id } = draft;
    if (!id || !confirm(`Take this record out of ${zone}?`)) return;
    return attempt(() => api.DELETE("/api/v1/records/{id}", { params: { path: { id } } }));
  }
</script>

<section aria-label="Records in {zone}">
  <h3>Records in {zone}</h3>
  <p><small>Where the domain above {zone} is managed, enter these, and no other name servers:</small></p>
  <ul>
    {#each servers as server (server.name)}
      <li>
        <small>{hostName(server.host)}</small>
        <code class="whole">{zone} NS {server.name}</code>
        <code class="whole">{server.name} A {server.address}</code>
        {#if server.ipv6}<code class="whole">{server.name} AAAA {server.ipv6}</code>{/if}
      </li>
    {/each}
    {#if answered?.ds && !unsigned.length}
      <li>
        <small>DNSSEC, so that nobody can answer in their place</small>
        <code class="whole">{zone} DS {answered.ds}</code>
        <small>or, if you are asked for the key:</small>
        <code class="whole">{zone} DNSKEY {answered.dnskey}</code>
      </li>
    {/if}
  </ul>
  {#if unsigned.length}
    <p><small>The entry for DNSSEC comes here once {unsigned.join(" and ")} {unsigned.length === 1 ? "answers" : "answer"} with signatures.</small></p>
  {/if}
  {#if hosts.length === 1}
    <p>
      <small>
        While {hostName(hosts[0]!)} is down, nothing in {zone} is found{servers.length > 1 ? ": all these names lead to it" : ""}. Add the zone to a
        second host as well.
      </small>
    </p>
  {/if}
  {#if records.length || ways.length}
    <ul>
      {#each records as record (record.id)}
        <li>
          {#if editable}
            <button type="button" class="link" aria-pressed={draft.id === record.id} onclick={() => edit(record)} disabled={busy}>
              {short(record.name)}
            </button>
          {:else}
            <span>{short(record.name)}</span>
          {/if}
          <small>{record.data.type}</small>
          <code title={says(record.data)}>{says(record.data)}</code>
        </li>
      {/each}
      {#each ways as way (way.name)}
        <li><span>{short(way.name)}</span> <small>leads to {way.vm} by itself, as its web address</small></li>
      {/each}
    </ul>
  {:else}
    <p><small>Nothing in it yet. Web addresses of machines come by themselves.</small></p>
  {/if}

  {#if editable}
    <fieldset disabled={busy}>
      <label>
        Type
        <select bind:value={draft.type}>
          {#each Object.entries(TYPES) as [type, label] (type)}<option value={type}>{label}</option>{/each}
        </select>
      </label>
      <label>
        Name
        <input bind:value={draft.name} maxlength="253" spellcheck="false" autocapitalize="off" placeholder={draft.type === "TLSA" ? "_25._tcp.mail" : `@ for ${zone} itself`} />
      </label>
      {#if draft.type === "MX"}
        <label>Preference, lower first <input type="number" bind:value={draft.preference} min="0" max="65535" /></label>
      {:else if draft.type === "SRV"}
        <div class="triple">
          <label>Priority <input type="number" bind:value={draft.priority} min="0" max="65535" /></label>
          <label>Weight <input type="number" bind:value={draft.weight} min="0" max="65535" /></label>
          <label>Port <input type="number" bind:value={draft.port} min="0" max="65535" /></label>
        </div>
      {:else if draft.type === "CAA"}
        <label>
          About
          <select bind:value={draft.tag}>
            <option value="issue">issue: who may make certificates</option>
            <option value="issuewild">issuewild: who may for all names below</option>
            <option value="iodef">iodef: where to report others</option>
          </select>
        </label>
      {/if}
      {#if draft.type === "TXT"}
        <label>Text <textarea bind:value={draft.to} rows="3" maxlength="4000" spellcheck="false" placeholder="v=spf1 mx -all"></textarea></label>
      {:else if draft.type === "TLSA"}
        <label>
          Which one
          <textarea bind:value={draft.to} rows="3" maxlength="255" spellcheck="false" autocapitalize="off" placeholder="3 1 1 and the SHA-256 of the public key"></textarea>
          <small>
            It counts once the entry for DNSSEC is made above {zone}. Mail servers that go by it deliver nothing while it is wrong: before the
            server gets another key, add that one here too.
          </small>
        </label>
      {:else}
        <label>
          {draft.type === "A" || draft.type === "AAAA" ? "Address" : draft.type === "CAA" ? "Authority" : "Leads to"}
          <input
            bind:value={draft.to}
            maxlength="255"
            spellcheck="false"
            autocapitalize="off"
            placeholder={{ A: "203.0.113.7", AAAA: "2001:db8::7", CAA: "letsencrypt.org" }[draft.type as string] ?? "mail.example.org"}
          />
        </label>
      {/if}
      {#if problem}<p role="alert">{problem}</p>{/if}
      <div class="actions">
        <button type="button" onclick={save} disabled={!draft.to.trim()}>{draft.id ? "Save the record" : "Add the record"}</button>
        {#if draft.id}
          <button type="button" onclick={() => (draft = empty())}>Cancel</button>
          <button type="button" onclick={remove}>Remove</button>
        {/if}
      </div>
    </fieldset>
  {/if}
</section>

<style>
  ul {
    display: grid;
    gap: 0.5rem;
    margin: 0 0 1rem;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: 0.5rem;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* A key has hundreds of characters: one line of it, the rest where it is changed. */
  code {
    flex-basis: 100%;
    min-width: 0;
    overflow: hidden;
    font-size: 0.8rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  code.whole {
    white-space: normal;
  }
  .triple {
    display: flex;
    gap: 0.75rem;
  }
  .triple label {
    flex: 1;
    min-width: 0;
  }
</style>
