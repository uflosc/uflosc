# uflosc

**One way to run every machine and every cloud.** A [falkOSS](https://falkoss.org) project.

uflosc is cloud software for everyone: it is meant to turn your own machines and rented servers into one cloud with
virtual machines, networks and DNS – the same at home and at a provider, so that moving between clouds stays easy.

uflosc is at its beginning: before 1.0, a new minor version may break things, and the changelog says what to do. `cargo install
--locked uflosc` builds the management layer; it is a container image, too ([In a container](docs/server.md#in-a-container)). What there is: the **management layer** – a designer in the browser for networks, virtual
machines and hosts, the API behind it, sign-in with [kernoid](https://github.com/kernoid) – and an **agent** that makes
running virtual machines known to it. A second agent runs on a **host** with omaflake and makes, starts and stops the
planned machines there; it is new and tried with one real machine so far. As the **hypervisor**, uflosc runs them itself; so far
that is tried on one machine. It also builds the planned networks, also across hosts with WireGuard; that is tested in virtual machines only. A gateway gives machines web addresses with certificates, leads ports from outside to them, and answers for whole zones of DNS, signed with DNSSEC.

Why uflosc exists and what it wants to become: the [whitepaper](https://github.com/uflosc/whitepaper). How it is meant to work:
[docs/design.md](docs/design.md); what comes next: [docs/roadmap.md](docs/roadmap.md); how the software is built:
[docs/concept.md](docs/concept.md).
The documentation is at [uflosc.dev](https://uflosc.dev).

| Path | What |
|---|---|
| [crates/](crates/) | the Rust core: `uflosc-core` (the domain), `-store` (the signed journal), `-service` (the one layer every interface uses), `-api` (HTTP/JSON), `-tui` (terminal), `uflosc` (the command line); `-protocol`, `-agent` (the agent in the machines) and `-host` (the agent on a host) |
| [web/](web/) | the designer – Svelte and TypeScript, embedded into the binary |
| [nix/](nix/) | uflosc for NixOS: the programs, the hypervisor, its images, installer and updates, and their tests |
| [api/](api/) | the API description in OpenAPI, generated from the code |
| [docs/](docs/) | the documentation site – Jekyll, published by GitHub Actions |

The brand kit lives in its own repository, [uflosc/brand](https://github.com/uflosc/brand).

## Try it

```sh
(cd web && pnpm install && pnpm build)   # the web app the binary embeds
cargo run -p uflosc -- serve             # the designer and the API on http://127.0.0.1:18110
cargo run -p uflosc -- tui               # the machines in the terminal
cargo run -p uflosc -- describe          # the cloud as text, from the running server
cargo run -p uflosc -- preview cloud.toml  # what such a text would change
cargo run -p uflosc -- apply cloud.toml    # makes it the plan, after asking
```

Sign-in, and an address for agents: [docs/server.md](docs/server.md). The agent on a host:
[docs/host.md](docs/host.md). The agent in a machine and its module for
[omaflake](https://omaflake.app): [docs/agent.md](docs/agent.md).

## The name

```
Universal   any hardware, any size, any provider
Free Libre  use, study, change and share it
Open Source the code is public
Cloud       machines, networks and storage as one
            → uflosc
```

*uflosc* stands for **U**niversal **F**ree **L**ibre **O**pen **S**ource **C**loud, spoken “you-flosk”. *Universal* is the promise:
the same cloud on any hardware, so that moving from one provider to another stays easy. The command is `ufl`.

## Principles

- **Everything included** – one edition, every feature free; no paid tiers, licence keys or unlocks.
- **No telemetry** – only connections that are technically needed or that users start themselves.
- **In the open** – issues, plans, reviews and decisions happen in public.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Every commit is signed off under the
[Developer Certificate of Origin](https://developercertificate.org) (`git commit -s`); there is no CLA.

## Licence

[AGPL-3.0-or-later](LICENSES/AGPL-3.0-or-later.txt), an SPDX header in every source file ([REUSE](https://reuse.software)). The
text of the documentation in `docs/` is under [CC BY 4.0](LICENSES/CC-BY-4.0.txt), the description of the API
(`api/openapi.json`) under [MIT](LICENSES/MIT.txt), so that every client may generate code from it. The
copies of the brand's artwork are under [CC BY-ND 4.0](LICENSES/CC-BY-ND-4.0.txt); the brand (name, logo, marks)
itself is not covered by any licence.

© 2026 falkOSS – Falcon Lake Open Source Software gUG (haftungsbeschränkt) i. G. and the uflosc contributors
