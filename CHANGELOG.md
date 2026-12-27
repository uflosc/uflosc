# Changelog

What changes from release to release, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), the versions [Semantic Versioning](https://semver.org) – before
1.0 a minor version (0.2) may break things, and says here what to do.

## [Unreleased]

Nothing is released yet. What there is so far, and how far it is tried, is in the README.

### Added

- The management layer as a container image, `ghcr.io/uflosc/uflosc`, for x86-64 and ARM64, with `deploy/compose.yaml`
  ([In a container](docs/server.md#in-a-container)).

### Changed

- On kernoid 0.11. Clouds, their journals and keys stay as they are.
- The text of the documentation is under CC BY 4.0, the description of the API (`api/openapi.json`) under MIT; the
  software stays AGPL-3.0-or-later.
