#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Pins the module omaflake/uflosc-machine of omaflake's catalog to a commit of this repository, on NixOS and macOS:
#   scripts/pin-omaflake-module.sh <checkout of omaflake/catalog> [commit]
# Raise the module's version and run the catalog's tools/catalog.py afterwards. Works before the commit is pushed: the
# source is put into the store under the name fetchzip gives it, with the same hash.
set -eu
checkout=$(cd "$(dirname "$0")/.." && pwd)
catalog=$(cd "$1" && pwd)
rev=$(git -C "$checkout" rev-parse "${2:-HEAD}^{commit}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/source"
git -C "$checkout" archive "$rev" | tar -x -C "$work/source"
store=$(nix-store --add-fixed --recursive sha256 "$work/source")
src=$(nix hash path "$store")
files="$catalog/modules/omaflake/nixos/uflosc-machine/agent.nix $catalog/modules/omaflake/macos/uflosc-machine/agent.nix"
fake=sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
pin() {
  for file in $files; do
    sed -e "s|rev = \".*\"|rev = \"$rev\"|" -e "s|^    hash = \".*\"|    hash = \"$src\"|" \
      -e "s|cargoHash = \".*\"|cargoHash = \"$1\"|" "$file" > "$work/agent.nix"
    cat "$work/agent.nix" > "$file"
  done
}
# The hash of the crates is what Nix says it got instead of the fake one.
pin "$fake"
cargo=$(nix build --no-link --impure --expr \
  "((builtins.getFlake \"nixpkgs\").legacyPackages.\${builtins.currentSystem}.callPackage ${files%% *} { }).cargoDeps" \
  2>&1 | sed -n 's/.*got: *//p' | tail -1)
[ -n "$cargo" ] || { echo "no hash for the crates" >&2; exit 1; }
pin "$cargo"
echo "$rev"
