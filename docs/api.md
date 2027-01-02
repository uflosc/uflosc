---
title: API
nav_order: 5
---

# The API

uflosc serves its API on the device itself: `uflosc serve` listens on `http://127.0.0.1:18110`, the web
app at `/`, the API under `/api/v1`. Requests and answers are JSON; an error is `{"error": "…"}` with a fitting
status, and with `"field": "ways.0.name"` if it is about one field of the request.

The full description in OpenAPI is [`api/openapi.json`](https://github.com/uflosc/uflosc/blob/main/api/openapi.json)
– generated from the code by `uflosc openapi`, and checked by CI to match it. A running server gives the same at
`/api/v1/openapi.json`.

A request that changes something carries the header `kernoid-csrf` (any value); a page of another site cannot send it.
With a login, a request carries the session of the browser or `Authorization: Bearer <access token>` – that of [a service
account](server.md#programs-such-as-ci), or of a person at [a command line](server.md#at-a-command-line). Who may do what: [The server](server.md).

## Two at once

Whoever saves last wins, unless a request says what it is meant for: `/api/v1/cloud` has a version of every network, machine, rule, redirect, record and host in
`revisions`. Sent along as `If-Match: "<revision>"` with PUT or DELETE, the answer is 412 if somebody changed it since, and nothing happens. Asking a
machine to run does not change its version. A [text](description.md) has its own way: the code of its preview.

## Paths

| Method | Path | What | Role |
|---|---|---|---|
| GET | `/api/v1/login` | whether there is a login, its provider, and the application of the command line there | anybody |
| GET | `/api/v1/cloud` | the whole cloud: networks, machines, rules, redirects, hosts, zones of DNS with their name servers and what to enter above them, records, guests, places in the designer, who asks (`me`, with the page of their account), and the version of uflosc | viewer |
| GET | `/api/v1/description` | networks, machines, rules and redirects [as a text](description.md) says them: JSON, or TOML with `Accept: application/toml` | viewer |
| POST | `/api/v1/description/preview` | what such a text [would change](description.md#what-would-change); changes nothing. With a `picture` to draw it from. JSON, or TOML with `Content-Type: application/toml` | viewer |
| GET | `/api/v1/description/since` | what was changed [since a text was applied](description.md#in-the-designer), with a `picture`; 404 if none was | viewer |
| POST | `/api/v1/description/apply?preview=<code>` | [makes such a text the plan](description.md#making-it-the-plan), all at once: what the preview with this `code` showed, else 409. `&remove=<names>`: machines that may go; `&start=<names>`: machines to ask again to run | operator |
| GET | `/api/v1/history` | the latest changes, who made them and when: `?limit=` entries, 1 to 500, 100 without it; `&before=<entry>` goes on from there | viewer |
| GET | `/api/v1/events` | what happened by itself ([below](#events)): `?after=<id>` for what came after that one, `&limit=`, 1 to 2000, 500 without it | viewer |
| GET | `/api/v1/access` | who decides who gets in – kernoid, another provider, or nobody without a login – and the page for it | admin |
| POST | `/api/v1/zones/{name}/check`, `/api/v1/ways/{name}/check`, `/api/v1/redirects/{id}/check` | looks now [what others see](hypervisor.md#what-others-see) of a zone, a web address or the names of a redirect, at most every ten seconds | viewer |
| POST, PUT, DELETE | `/api/v1/networks[/{id}]` | a network: `{"name": "inside", "cidr": "10.10.0.0/24"}` – without `cidr` the next free one; `"closed": true` lets its machines reach each other only by a rule; `"outside"` is what they [reach outside](hypervisor.md#what-is-outside): `internet` (a new network), `all` or `nothing` | operator |
| POST, PUT, DELETE | `/api/v1/rules[/{id}]` | a rule that allows something ([below](#rules)) | operator |
| GET | `/api/v1/reach?from=<id>&to=<id>&service=tcp/5432` | whether the plan lets one machine reach another, and why; `to` may also be an IPv4 address outside the cloud | viewer |
| POST, PUT, DELETE | `/api/v1/vms[/{id}]` | a planned machine; it gets a free address in each of its `networks` and keeps it. `ways` are its [web addresses](hypervisor.md#web-addresses), `ports` its [ports from outside](hypervisor.md#ports-from-outside), `leaves_through` the host it [leaves for the internet through](hypervisor.md#leaving-through-another-host), if not its own | operator |
| POST | `/api/v1/vms/{id}/console` | a ticket for [the console](#consoles) of a machine | admin |
| GET | `/api/v1/vms/{id}/console/stream?ticket=<ticket>` | that console, as a WebSocket | admin |
| PUT | `/api/v1/vms/{id}/console` | whether the one of this machine can be opened: `{"on": false}` also closes it | admin |
| PUT | `/api/v1/consoles` | the same for all machines | admin |
| POST, PUT, DELETE | `/api/v1/redirects[/{id}]` | [names that lead to a web address elsewhere](hypervisor.md#redirects): `{"names": ["example.org", "www.example.org"], "target": "https://www.example.com", "host": "<id>"}`; `"path": false` leaves the path out, `"permanent": true` lets browsers remember it | operator |
| PUT | `/api/v1/places/{id}` | where something is drawn: `{"x": 48, "y": 200}` | operator |
| POST, PUT, DELETE | `/api/v1/hosts[/{id}]` | a host: with `endpoint`, `ipv6`, `zones` and [`name_servers`](hypervisor.md#names-of-your-own-for-the-name-servers) one that is [reached from everywhere](hypervisor.md#several-hosts-and-a-gateway) and answers for [zones of DNS](hypervisor.md#dns). With `changing` (`true` or `false`) its [address changes by itself](hypervisor.md#a-host-whose-address-changes), and `address_service` is whom to ask for it; left out, both stay as they are. In the cloud, `changing` says where such hosts are, since when (`changed_ms`), who says so (`by`) and the `problem` | admin |
| POST, PUT, DELETE | `/api/v1/records[/{id}]` | [a record of DNS](hypervisor.md#records-of-your-own) in one of these zones: `{"name": "example.org", "data": {"type": "MX", "preference": 10, "server": "mail.example.org"}}` | admin |
| POST, PUT, DELETE | `/api/v1/transfers[/{id}]` | [who else may fetch a zone](hypervisor.md#letting-others-fetch-a-zone): `{"zone": "example.org", "name": "Registrar", "addresses": ["203.0.113.7"], "notify": ["203.0.113.7"], "keys": [{}]}`. A key without a `secret` is made; the answer has it in `secrets`, this once. PUT names all keys there are to be: the `name` alone keeps one | admin |
| POST, PUT, DELETE | `/api/v1/copies[/{id}]` | [zones managed elsewhere](hypervisor.md#zones-managed-elsewhere) that hosts fetch and answer for: `{"zone": "example.org", "hosts": ["<id>"], "from": ["203.0.113.7"], "keys": [{}]}`; the keys as above. In the cloud, `copies` says for every host the `serial` it has, when it last heard that this is the newest (`checked_ms`), whether it has `expired`, and the `problem` | admin |
| POST, DELETE | `/api/v1/dynamics[/{id}]` | [names whose address a device reports](hypervisor.md#names-for-changing-addresses-dyndns): `{"name": "home.example.org"}`. The answer has the `password`, this once, and the `url` to report at. In the cloud, `dynamics` says the addresses, since when (`changed_ms`), when it reported last (`seen_ms`) and the `problem` | admin |
| POST | `/api/v1/dynamics/{id}/password` | another password for it; the one before is worth nothing any more | admin |
| POST, PUT, DELETE | `/api/v1/announcements[/{id}]` | [names at providers elsewhere](hypervisor.md#telling-providers-elsewhere) that lead to a host whose address changes: `{"host": "<id>", "name": "home.example.net"}` with `"web": {"url": "https://dyn.example.net/nic/update", "user": "me", "password": "…"}` or `"dns": {"server": "203.0.113.5", "zone": "example.net", "key": {"name": "theirs", "secret": "…"}}`. In the cloud, `announcements` says which `addresses` were taken, when (`told_ms`), the `problem`, and whether it has `stopped`; no password | admin |
| PUT, DELETE | `/api/v1/updates` | where devices report: `{"name": "dyn.example.org", "host": "<id>"}` | admin |
| POST | `/api/v1/updates/check` | looks now where that address leads for others, at most every ten seconds | viewer |
| POST | `/api/v1/invites` | an invite for one agent: `{"vm": "<id>", "hours": 1}`, both optional | admin |
| PUT, DELETE | `/api/v1/guests/{id}` | which machine a guest is: `{"vm": "<id>"}`; DELETE puts it out | admin |

`uflosc commands` prints what the [command line](server.md#at-a-command-line) can do with this API, in JSON, for interfaces that offer the same:
every command with the role it needs, its arguments and options, and what each of them takes, such as a machine (`vm`). It is in the repository as
`api/commands.json`.

## Events

The history has what people changed; the events are what happened by itself. Each has an `id` that grows, `time_ms`, the `host` that said it, what it is
`about` (`kind`, `id` and `name`), its `state` since, and a `text` in the words of the agent, if there is one.

| `about.kind` | `state` |
|---|---|
| `host` | `online`, `offline`: its agent reports, or has missed three reports; `problem`, `solved` |
| `vm` | `working`, `running`, `stopped`, `gone`; `problem`, `solved` |
| `guest` | the agent in a machine: `online`, `offline`, `problem`, `solved` |
| `way`, `port`, `zone` | a web address or a name of a redirect without a certificate, a port the host cannot listen at, a zone it cannot fetch from elsewhere: `problem`, `solved` |

To follow along, ask again with the last `id` as `after`; hosts report every ten seconds. The latest 2000 are kept, in memory: after a restart of the
management layer they start anew. What is wrong at that time is said again, machines that run already are not.

## Rules

Hypervisors enforce them for their machines ([Networks](hypervisor.md#networks)), between two of them both, and for a machine that
[links itself](agent.md#into-its-networks) to its networks the host it goes to. The agent of a host in `/cloud` says `"ruled": true` once it has
taken them up as they are now. What `/reach` answers is what the plan says, not whether everybody has.

```json
{
  "from": { "kind": "vm", "id": "…" },
  "to": { "kind": "network", "id": "…" },
  "services": [{ "kind": "tcp", "from": 5432, "to": 5432 }, { "kind": "ping" }],
  "note": "the shop"
}
```

- **Rules only allow**, in one direction; their order means nothing, and answers belong to what they allow. `udp` is written like `tcp`,
  `{ "kind": "all" }` is everything.
- **In an open network** all reach all. In a closed one, and always from one network into another, only what a rule allows goes.
- **Machines that share a network** talk there. Between networks, the first one of each machine counts.
- **Rules are for what is in the cloud.** What is outside, the network of a machine says for all in it.
- **What a rule names stays**: a machine or network cannot be removed before its rules.

## Consoles

`/cloud` says for every machine in `consoles` whether [its console](hypervisor.md#the-console-of-a-machine) can be opened (`problem` is why not), whether it is switched
`on`, and who has it open (`by`); `consoles_on`, whether the cloud allows any, and `me.console`, whether you may: as an administrator. `POST /api/v1/vms/{id}/console` answers
`{"ticket": "…", "expires_ms": …}`. The ticket opens the WebSocket once, within 30 seconds, for the same person and machine. A browser has to come from uflosc's own page (`Origin`);
a program sends its token as everywhere, and neither an `Origin` nor a cookie.

- **Binary messages** are bytes, both ways: what is typed, at most 64 KiB at once, and what the machine writes. Text messages are ignored.
- **What the machine writes is not to be trusted.** Show it in a terminal that sets no titles, opens no links, does not touch the clipboard and answers no questions.
- **It is closed with code 4000**, and the reason is a word: `left`, `logged_out`, `no_role`, `idle` (15 minutes), `long` (eight hours), `slow` (the browser did not take it),
  `switched_off`, `off` (the machine), `host` (it does not answer), `restart`, or `refused` if it could not be opened after all.

The paths under `/api/v1/agent/` and `/api/v1/host-agent/` are for uflosc's own agents and may change: [The agent](agent.md).
