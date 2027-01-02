<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page with who gets in: one's own role, what the roles may do, and where they are given. uflosc keeps no list of people. -->
<script lang="ts">
  import { api, type Cloud } from "./api";
  import type { components } from "./api-types";
  import ConsoleSwitch from "./ConsoleSwitch.svelte";
  import Icon from "./Icon.svelte";

  let { cloud, done }: { cloud: Cloud; done: () => Promise<void> } = $props();

  const me = $derived(cloud.me);
  let access = $state<components["schemas"]["AccessView"] | null>(null);
  let problem = $state("");

  // Only administrators are told where roles are given. It stays the same as long as the server runs.
  const asks = $derived(me.login && me.role === "admin");
  $effect(() => {
    if (!asks) return void (access = null);
    api.GET("/api/v1/access").then(
      ({ data, error }) => ([access, problem] = [data ?? null, error?.error ?? ""]),
      () => (problem = "The server cannot be reached."),
    );
  });

  const ROLES = [
    ["viewer", "See the cloud."],
    ["operator", "Also change networks, rules, machines and redirects, and start and stop machines."],
    ["admin", "Also change hosts, zones and what is in them, invite agents and put them out, and open the consoles of machines."],
  ] as const;
</script>

<div class="people">
  {#if me.login}
    <section>
      <h2>You</h2>
      <p class="who">
        <strong>{me.name ?? "Signed in"}</strong>
        {#if me.email && me.email !== me.name}<span>{me.email}</span>{/if}
      </p>
      {#if me.account_url}
        <a class="link" href={me.account_url} target="_blank" rel="noopener noreferrer">Account and security<Icon sign="outside" /><span class="unseen">opens in a new tab</span></a>
      {/if}
    </section>
  {:else}
    <section>
      <h2>Only this computer gets in</h2>
      <p>There is no login. Whoever uses this computer is admin, and nobody gets in from elsewhere.</p>
      <p>
        To let others in, or to reach uflosc from outside, it needs a login:
        <a class="link" href="https://uflosc.dev/server.html#with-kernoid" target="_blank" rel="noopener noreferrer">How to set it up<Icon sign="outside" /><span class="unseen">opens in a new tab</span></a>
      </p>
    </section>
  {/if}

  <section>
    <h2>What the roles may do</h2>
    <dl>
      {#each ROLES as [role, may] (role)}
        <dt class:mine={me.role === role}>{role}</dt>
        <dd>{may}{#if me.role === role}<b>{me.login ? "Your role" : "Whoever is here"}</b>{/if}</dd>
      {/each}
    </dl>
  </section>

  <section>
    <h2>Consoles</h2>
    <ConsoleSwitch {cloud} {done} />
  </section>

  {#if me.login}
    <section>
      <h2>Who gets in</h2>
      <p>
        {#if access?.source === "login"}Accounts and roles are kept where you sign in, not here.
        {:else if access}Accounts and roles are kept in kernoid, in the project of this cloud.
        {:else}Accounts and roles are kept where you sign in. Administrators give them.{/if}
        Without a role nobody sees anything.
      </p>
      {#if problem}<p class="error" role="alert">{problem}</p>{/if}
      {#if access?.manage_url}
        <a class="main" href={access.manage_url} target="_blank" rel="noopener noreferrer">Change in kernoid<Icon sign="outside" /><span class="unseen">opens in a new tab</span></a>
      {/if}
      <p><small>A role that is given or taken away counts from the next sign-in on, which is needed after eight hours at most. Until then an open console stays open, and others can be opened.
        To put somebody out at once, end their sessions where they sign in as well.
        <a class="link" href="https://uflosc.dev/server.html#with-kernoid" target="_blank" rel="noopener noreferrer">What that needs<Icon sign="outside" /><span class="unseen">opens in a new tab</span></a></small></p>
    </section>
  {/if}
</div>

<style>
  .people {
    display: grid;
    gap: 2rem;
    align-content: start;
    max-width: 46rem;
    overflow-y: auto;
    padding: 1rem;
  }
  section {
    display: grid;
    gap: 0.6rem;
    justify-items: start;
  }
  h2 {
    margin: 0;
  }
  .who {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.7rem;
    overflow-wrap: anywhere;
  }
  .who span {
    color: var(--muted-text);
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
  dl {
    grid-template-columns: 6rem minmax(0, 1fr);
    gap: 0;
    width: 100%;
  }
  :is(dt, dd) {
    padding: 0.55rem 0;
    border-top: 1px solid var(--border);
  }
  dt {
    color: var(--fg);
    font-weight: 600;
  }
  .mine {
    box-shadow: inset 3px 0 var(--accent);
  }
  dt {
    padding-left: 0.7rem;
  }
  dd {
    display: grid;
    gap: 0.15rem;
  }
  b {
    color: var(--accent);
    font-weight: 600;
  }
</style>
