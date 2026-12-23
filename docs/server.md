---
title: The server
nav_order: 3
---

# The server

`uflosc serve` is the management layer: the designer at `/`, the [API](api.md) under `/api/v1`. It needs no database and
runs anywhere – it plans, and hears from agents; machines are started by [the agent on their host](host.md).

A cloud lives in one folder, `~/.local/share/uflosc` unless `--data` says otherwise:

- `events.jsonl` – every change, one signed event per line. The cloud is what these events make of it.
- `cloud.key` – the key that signs them, and what agents know the cloud by. **Back it up and keep it secret:** without it
  the events cannot be read, and whoever has it can speak for the cloud.

One program at a time can have a cloud open.

## Without a login

`uflosc serve` answers on `127.0.0.1:18110` only, and whoever uses this computer is the admin. Requests under another
host name are refused.

## With kernoid

Anything but this computer needs a login. uflosc signs people in with [kernoid](https://github.com/kernoid) – by OpenID
Connect, through the crate `kernoid-auth`. In kernoid, make a project with the roles `viewer`, `operator` and `admin`,
and an application in it with the redirect address `https://<your address>/auth/callback`. Then `uflosc serve
--config uflosc.toml`:

```toml
listen = "127.0.0.1:18110"            # behind a proxy with TLS

[login]
issuer = "https://id.example.org"
client_id = "…"
client_secret = "…"                   # keep this file readable by the server only
redirect_uri = "https://cloud.example.org/auth/callback"
```

| Role | May |
|---|---|
| viewer | see the cloud |
| operator | also change networks and machines |
| admin | also change hosts, invite agents and put them out |

Somebody without one of these roles sees nothing. Sessions are kept in memory: after a restart everybody signs in again.
Tested against a provider in uflosc's tests; with a running kernoid: **OPEN**.

## An address for agents

Machines have to reach the cloud; the designer does not have to be reachable for them. So agents get an address of
their own, where nothing else is served:

```sh
uflosc serve --agents 192.168.1.10:18111
```

or in the configuration `agents = "192.168.1.10:18111"`, and `agents_url` where machines see another address than the
server does (a proxy, a name). What agents and cloud say is signed on both sides, but not encrypted: beyond a network
you trust, put a proxy with TLS in front and set `agents_url = "https://…"`.
