# Contributing to uflosc

Thank you for helping. The rules for every uflosc repository – sign-off, licences, everything included, no
telemetry – are in the [organisation's CONTRIBUTING.md](https://github.com/uflosc/.github/blob/main/CONTRIBUTING.md).
This file adds how to work on this one.

## Build and test

Rust from `rust-toolchain.toml`, Node 26 and pnpm (the version in `web/package.json`).

```sh
(cd web && pnpm install && pnpm build)
cargo fmt --check && cargo clippy --all-targets && cargo test
cargo run -q -p uflosc -- openapi > api/openapi.json && (cd web && pnpm api)   # after changing the API
cargo run -q -p uflosc -- commands > api/commands.json                 # after changing the command line
(cd web && pnpm check)
cargo deny check
scripts/check-age.py                                                  # after changing Cargo.lock
```

The hypervisor is tested as a whole on Linux with Nix and KVM; CI does not do it yet (**OPEN**):

```sh
nix build .#checks.x86_64-linux.hypervisor.driver && result/bin/nixos-test-driver    # also: dns, installer, link, login, machine, network, proxy, update
```

`modules` only evaluates what the flake gives out, and needs no KVM: `nix build .#checks.x86_64-linux.modules`.

Two more run it in an emulated computer of another architecture, without KVM in the builder: `arm64`, which needs a builder
for `aarch64-linux`, and `riscv64`, which builds all of NixOS for RISC-V first, for hours.

## Rules

- **One core, many interfaces:** the terminal interface, the API and the command line work through `uflosc-service`
  only; the web app and the apps use the API.
- **Dependencies:** open ranges in `Cargo.toml` (`"1.0.228"`, not `"=1.0.228"`), pinned by `Cargo.lock`; exact versions
  in `package.json`. Each the newest that is at least 14 days old – `scripts/check-age.py` for Cargo,
  `minimumReleaseAge` in `web/pnpm-workspace.yaml` for pnpm; a fix for a security advisory and falkOSS's own crates
  (named in the script) may be younger. Each has its reason in `dependencies.toml`: what kernoid or a few lines of our
  own can do needs none.
- **The TUI** can be used with the keyboard alone and with the mouse: a click does what the key does.
