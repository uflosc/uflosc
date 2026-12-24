# SPDX-License-Identifier: AGPL-3.0-or-later
# The programs of uflosc: `uflosc` with the web app in it, `uflosc-host` and `uflosc-agent`.
{ lib, stdenv, cmake, rustPlatform, fetchPnpmDeps, pnpm_12, pnpmConfigHook, nodejs_26 }:

let
  version = "0.0.0";
  root = ../.;

  web = stdenv.mkDerivation (final: {
    pname = "uflosc-web";
    inherit version;
    src = lib.cleanSourceWith {
      src = ../web;
      filter = path: _: !(lib.elem (baseNameOf path) [ "node_modules" "dist" ]);
    };
    nativeBuildInputs = [ nodejs_26 pnpm_12 pnpmConfigHook ];
    pnpmDeps = fetchPnpmDeps {
      inherit (final) pname version src;
      pnpm = pnpm_12;
      fetcherVersion = 5;
      hash = "sha256-t8ymp+x0Ht4UPFRxZkxxl+Rx8hMigs3gz+2Y7YXud+w=";
    };
    buildPhase = "pnpm build";
    installPhase = "cp -r dist $out";
  });
in
rustPlatform.buildRustPackage {
  pname = "uflosc";
  inherit version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../crates ../api ];
  };
  cargoLock = {
    lockFile = ../Cargo.lock;
    # The commit of kernoid that Cargo.toml names; one hash counts for all its crates.
    outputHashes."kernoid-auth-0.10.0" = "sha256-KdJMiz2rTF3kEgcOJDymlsQhJ9m9EcoCYumyiWOs6iA=";
  };
  cargoBuildFlags = [ "-p" "uflosc" "-p" "uflosc-host" "-p" "uflosc-agent" ];
  nativeBuildInputs = [ cmake ];
  dontUseCmakeConfigure = true;
  # AWS-LC as its crate brings it, the version the tests run with, not the one of nixpkgs, which its hook asks for.
  preBuild = ''
    export AWS_LC_SYS_USE_SYSTEM=0
    mkdir -p web && cp -r ${web} web/dist
  '';
  # The CI runs the tests.
  doCheck = false;

  passthru = { inherit web; };
  meta = {
    description = "One way to run every machine and every cloud";
    homepage = "https://uflosc.org";
    license = lib.licenses.agpl3Plus;
    mainProgram = "uflosc";
  };
}
