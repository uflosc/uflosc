# uflosc-host

The agent of uflosc on a host: it makes, starts and stops the virtual machines of a cloud – with
[omaflake](https://omaflake.app), or itself with QEMU and KVM – and their networks. It touches only what it made, and
never deletes a machine.

Part of **uflosc** – one way to run every machine and every cloud: your own machines and rented servers as one cloud.
A [falkOSS](https://falkoss.org) project: everything included, no telemetry.

```sh
cargo install --locked uflosc-host
```

How it is set up: [docs/host.md](https://github.com/uflosc/uflosc/blob/main/docs/host.md).

Documentation: https://uflosc.dev/ · Source: https://github.com/uflosc/uflosc · Licence: AGPL-3.0-or-later.
