# uflosc

**One cloud on any hardware, from a single machine to a provider.** A [falkOSS](https://falkoss.org) project.

uflosc is planned as cloud software for everyone: it turns your own machines and rented servers into one cloud with
virtual machines, networks and DNS. The same software is meant to run at home and at a provider, so that moving
between clouds stays easy.

uflosc is at its beginning: there is nothing to install yet. What is planned: the
[whitepaper](https://github.com/uflosc/whitepaper) and [docs/concept.md](docs/concept.md).
The documentation is at [uflosc.dev](https://uflosc.dev).

| Path | What |
|---|---|
| [crates/](crates/) | the Rust core: `uflosc-core` (the domain), `-store`, `-app` (the one layer every interface uses), `-api` (HTTP/JSON), `-tui` (terminal), `uflosc` (the command line) |
| [web/](web/) | the web app – Svelte and TypeScript, embedded into the binary |
| [api/](api/) | the API description in OpenAPI, generated from the code |
| [docs/](docs/) | the documentation site – Jekyll, published by GitHub Actions |

The brand kit lives in its own repository, [uflosc/brand](https://github.com/uflosc/brand).

## Try it

The interfaces run, but show only the example data of the project template – no cloud functions yet.

```sh
(cd web && pnpm install && pnpm build)   # the web app the binary embeds
cargo run -- tui                         # the terminal interface
cargo run -- serve                       # the API and the web app on http://127.0.0.1:18110
```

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
copies of the brand's artwork are under [CC BY-ND 4.0](LICENSES/CC-BY-ND-4.0.txt); the brand (name, logo, marks)
itself is not covered by any licence.

© 2026 falkOSS – Falcon Lake Open Source Software gUG (haftungsbeschränkt) i. G. and the uflosc contributors
