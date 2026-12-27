# Changelog

What changes from release to release, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), the versions [Semantic Versioning](https://semver.org) – before
1.0 a minor version (0.2) may break things, and says here what to do.

## [Unreleased]

Nothing is released yet. What there is so far, and how far it is tried, is in the README.

### Added

- The management layer as a container image, `ghcr.io/uflosc/uflosc`, for x86-64 and ARM64, with `deploy/compose.yaml`
  ([In a container](docs/server.md#in-a-container)).
- The crates are made for crates.io, from the first release on: `cargo install --locked uflosc` builds the management layer,
  the designer in it. They name their dependencies with open ranges.

### Changed

- On kernoid 0.11. Clouds, their journals and keys stay as they are.
- The command lines are read by kernoid's own parser instead of clap: commands, options, defaults, variables and exit codes
  stay. Different are the wording of errors and help – the commands for units are listed now, too –, and an environment
  variable that is set but empty counts as not set. `uflosc-agent` with options but no command ends with 2, as without any.
- What `uflosc serve` logs has the time in front of each line.
- The text of the documentation is under CC BY 4.0, the description of the API (`api/openapi.json`) under MIT; the
  software stays AGPL-3.0-or-later.

### Removed

- The packages anyhow, clap, reqwest, tracing-subscriber and `@tsconfig/svelte`: kernoid's crates and a few lines of our own
  do what they did. `dependencies.toml` says why each package that is left is there.
