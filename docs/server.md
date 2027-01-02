---
title: The server
nav_order: 3
---

# The server

`uflosc serve` is the management layer: the designer at `/`, the [API](api.md) under `/api/v1`. It needs no database and
runs anywhere – it plans, and hears from agents; machines are started by [the agent on their host](host.md).

A cloud lives in one folder, `~/.local/share/uflosc` unless `--data` says otherwise:

- `events.jsonl` – every change, one signed event per line. The cloud is what these events make of it.
- `people.json` – what to call the people who changed something, by the id the journal has of them. It can be changed or deleted at any time, for somebody
  who wants to be forgotten: the history then shows the id.
- `cloud.key` – the key that signs them, and what agents know the cloud by. **Back it up and keep it secret:** without it
  the events cannot be read, and whoever has it can speak for the cloud.

One program at a time can have a cloud open.

`cargo install --locked uflosc` builds the released program, the designer in it (it needs Rust, a C compiler and CMake). `uflosc
licenses` prints the licences of what others made and is in it, `uflosc-agent` and `uflosc-host` have the same command, the
designer shows its own at `/licenses.txt`, and the image has them in `/usr/share/doc`.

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
client_secret = "…"                   # keep this file readable by the server only, or see below
redirect_uri = "https://cloud.example.org/auth/callback"
```

Instead of `client_secret`, `client_secret_file = "/path"` at the top, above `[login]`, names a file with nothing but the secret.
**After a logout** the provider's own page says that it is done. To have it lead back, register the address of the designer with the application
(`--post-logout-redirect-uri https://cloud.example.org/` at `kernoid app add`, or `kernoid app set-post-logout-redirect-uris` later) and write the same
above `[login]`: `after_logout = "https://cloud.example.org/"`. kernoid refuses the logout for an address it does not know.

A redirect address without TLS, such as `http://127.0.0.1:18110/auth/callback`, needs `allow_private = true` in `[login]`; that
also lets the provider be at a private address and without TLS. [The hypervisor](hypervisor.md#with-a-login) has options
for all this.

**With a name in `redirect_uri`** the designer still signs people in at `http://127.0.0.1:18110` on the computer itself, such as through SSH, if the application
has `http://127.0.0.1:18110/auth/callback` as a second redirect address.

kernoid names itself in its answers (`iss`, RFC 9207) and announces that. An answer that does not name it, names another
provider or has a parameter twice is refused: a proxy in between must not drop it. Where people reach the designer at
`http://localhost` or `http://127.0.0.1`, a kernoid from 0.12 on asks them to confirm each login, as it cannot tell which program on the device asks.

| Role | May |
|---|---|
| viewer | see the cloud |
| operator | also change networks and machines |
| admin | also change hosts, invite agents and put them out, and open [the consoles of machines](hypervisor.md#the-console-of-a-machine), where they are root |

**A role that is taken away** counts from the next login on, for a service account when it gets its next token, after an hour at most. To end it at once, end the
person's sessions in kernoid, which tells uflosc if the application has `https://<your address>/auth/backchannel-logout` as its address for that (`--backchannel-logout-uri`).
An open console looks every five seconds: it closes with the login, and for a service account also as soon as the role is gone. For a person the role alone changes
nothing until then, eight hours after the login at most.

A proxy before uflosc has to let WebSockets through for consoles, and must not write the query of addresses into its log – what is in there counts once and for half a minute.

Without one of these roles nobody sees anything, a service account neither. Sessions are kept in memory: after a restart everybody signs in again.
Tested against kernoid 0.14.1 on 2027-01-02 in virtual machines (`nix/test-login.nix`), and against 0.12.0 on 2026-12-28 on a Mac: the login through the browser's
steps, the name of who logged in, the three roles, somebody without one, logging out, the command line and a service account. Why a login failed is in the server's output (`journalctl -u uflosc`).

### In a container

The image `ghcr.io/uflosc/uflosc` has the management layer and the command line, for x86-64 and ARM64. The agents are not in it:
they belong on [the hosts](host.md) and in [the machines](agent.md). `deploy/compose.yaml` runs it with Docker Compose, with the configuration
`deploy/uflosc.toml` and the application's secret beside it:

```sh
sudo chown 65532 client-secret && sudo chmod 400 client-secret      # the container's user
docker compose up -d
```

It always needs a login there, because without one uflosc answers its own computer only – in a container, the container. People reach it at
port 18110, agents at 18111; both listen on `127.0.0.1` and speak plain HTTP, so a proxy with TLS belongs in front of them. The cloud, with its
key, is in the volume `/data`: back it up. `main` is the newest state that passed every check, `sha-<commit>` one of them,
`X.Y.Z` a release.

### At a command line

These commands ask a running management layer, with the rights of whoever signed in:

| Command | |
|---|---|
| `uflosc list machines` | also `networks`, `rules`, `hosts` and `domains` |
| `uflosc show web` | one machine, network, host or domain, and how it is |
| `uflosc start web`, `uflosc stop web` | asks a machine to run, or shuts it down |
| `uflosc remove web` | takes a machine out of the plan; asks for its name first, `--yes` does not |
| `uflosc reach web db tcp/5432` | whether the plan lets one machine reach another, and why. Ends with 0 if it may, and 2 if not |
| `uflosc vpn`, `uflosc enroll MacBook --system mac`, `uflosc revoke MacBook` | [your own devices](hypervisor.md#your-own-devices): where they get in, a new one, one that is out |
| `uflosc since`, `uflosc history` | what was changed since a text was applied; the latest changes, and who made them |
| `uflosc describe`, `preview`, `apply` | [the cloud as text](description.md) |

The designer has the same commands in its terminal, in the bar at the bottom (Alt+Shift+4): with your rights there, and nothing to install. Tab completes
names as well, Ctrl+R finds what you typed before, and a text for `preview` and `apply` is dropped into it or chosen. What was typed is kept in the
browser only; *Settings* forgets it. It reaches uflosc, no shell: neither of the server nor of a host. Beside it are the [consoles of machines](hypervisor.md#the-console-of-a-machine)
that are open; `console web` opens one, and only the designer has that command.

A server with a login wants to know who asks:

```sh
uflosc login --server https://cloud.example.org
```

It shows a code to enter in a browser, on any device, and keeps the login in `~/.local/state/uflosc/logins.json`, which only
this user can read: **whoever has this file is that person here.** `uflosc logout` ends the login and forgets it. `UFLOSC_SERVER` in the
environment takes the place of `--server`.

This needs a second application in kernoid, in the same project: a public one that hands out access tokens as JWTs. Its redirect address
is not used, but has to be there:

```sh
kernoid app add <project> --name "uflosc at a command line" --public --redirect-uri http://127.0.0.1/
kernoid app set-options <its client id> --jwt --offline-access
```

Its id goes into the configuration, above `[login]`: `cli_client_id = "…"`. With `--offline-access` a login lasts until it was not used
for 30 days, without it as long as the session in the browser.

### Programs, such as CI

A program signs in as a [service account](https://kernoid.dev/login/#service-accounts) of kernoid with one of the roles above in the
project, `viewer` for a preview, `operator` to apply. It needs no `uflosc login`; the environment says who it is:

| Variable | |
|---|---|
| `UFLOSC_SERVER` | the address of the server |
| `UFLOSC_ISSUER` | kernoid's address, as in `[login]` |
| `UFLOSC_PROJECT` | the id of the project |
| `UFLOSC_SERVICE_ACCOUNT` | the id of the service account |
| `UFLOSC_SERVICE_SECRET` | its secret – or `UFLOSC_SERVICE_SECRET_FILE`, a file with nothing else |

The journal names it by its id. Any program can do the same with an access token of the service account at [the API](api.md).

- **A role taken away** counts from the next token on: at a command line and for a program after about an hour at most.
- **Without TLS** no login is sent, except on this computer. `UFLOSC_ALLOW_HTTP=1` allows it, in a network of your own.

## An address for agents

Machines have to reach the cloud; the designer does not have to be reachable for them. So agents get an address of
their own, where nothing else is served:

```sh
uflosc serve --agents 192.168.1.10:18111
```

or in the configuration `agents = "192.168.1.10:18111"`, and `agents_url` where machines see another address than the
server does (a proxy, a name). What agents and cloud say is signed on both sides, but not encrypted: beyond a network
you trust, put a proxy with TLS in front and set `agents_url = "https://…"`.

## An address for devices that report theirs

For [names with changing addresses](hypervisor.md#names-for-changing-addresses-dyndns) the host that is reached from outside passes the reports on, through the
link between the hosts, to port 18112 of the host the management layer runs on. The NixOS module does all of it. Elsewhere:

```sh
uflosc serve --updates 10.10.0.1:18112
```

or in the configuration `updates = "10.10.0.1:18112"`. There is `GET /nic/update` and nothing else. Only your hosts should reach it: they say who asks
(`X-Forwarded-For`), and are believed.
