# SPDX-License-Identifier: AGPL-3.0-or-later
# The programs of uflosc: `uflosc` with the web app in it, `uflosc-host` and `uflosc-agent`.
{ lib, stdenv, cmake, rustPlatform, fetchPnpmDeps, pnpm_12, pnpmConfigHook, nodejs_26 }:

let
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;
  root = ../.;

  web = stdenv.mkDerivation (final: {
    pname = "uflosc-web";
    inherit version;
    src = lib.cleanSourceWith {
      src = ../web;
      filter = path: _: baseNameOf path != "node_modules";
    };
    nativeBuildInputs = [ nodejs_26 pnpm_12 pnpmConfigHook ];
    pnpmDeps = fetchPnpmDeps {
      inherit (final) pname version src;
      pnpm = pnpm_12;
      fetcherVersion = 5;
      hash = "sha256-guC2rDa5WbL/BmOpTKrl89axbpb1T0n8e8CJl47Q8Z4=";
    };
    # The commands of the program, which its terminal has, too.
    buildPhase = "mkdir ../api && cp ${../api/commands.json} ../api/commands.json && pnpm build";
    installPhase = "cp -r ../crates/uflosc-api/web $out";
  });
in
rustPlatform.buildRustPackage {
  pname = "uflosc";
  inherit version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      (lib.fileset.difference ../crates (lib.fileset.maybeMissing ../crates/uflosc-api/web))
      ../api
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [ "-p" "uflosc" "-p" "uflosc-host" "-p" "uflosc-agent" ];
  nativeBuildInputs = [ cmake ];
  dontUseCmakeConfigure = true;
  # AWS-LC as its crate brings it, the version the tests run with, not the one of nixpkgs, which its hook asks for.
  preBuild = ''
    export AWS_LC_SYS_USE_SYSTEM=0
    cp -r ${web} crates/uflosc-api/web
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
