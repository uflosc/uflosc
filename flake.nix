# SPDX-License-Identifier: AGPL-3.0-or-later
# uflosc for Nix: the programs, the NixOS module that makes a machine a hypervisor, and its images. Built on a Linux
# host; images need no KVM to be built.
{
  description = "One way to run every machine and every cloud";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      systems = [ "x86_64-linux" "aarch64-linux" ];
      each = make: lib.genAttrs systems (system: make nixpkgs.legacyPackages.${system});
      # A system of NixOS as an image (nix/image.nix), with modules of one's own.
      system = platform: modules: lib.nixosSystem { modules = [ { nixpkgs.hostPlatform = platform; } ./nix/image.nix ] ++ modules; };
    in
    {
      nixosModules.hypervisor = {
        imports = [ ./nix/hypervisor.nix ];
        uflosc.hypervisor.source = self;
      };

      lib = {
        # An image machines are made from: `guest "x86_64-linux" [ modules ]`.
        guest = platform: modules: (system platform ([ ./nix/guest.nix ] ++ modules)).config.system.build.uflosc-image;
        # A hypervisor with the management layer, as a disk: `server "x86_64-linux" [ modules ]`.
        server = platform: modules: (system platform ([ self.nixosModules.hypervisor ./nix/server.nix { _module.args = { inherit (self.lib) guest; }; } ] ++ modules)).config.system.build.uflosc-image;
      };

      packages = each (pkgs: {
        default = pkgs.callPackage ./nix/package.nix { };
        guest = self.lib.guest pkgs.stdenv.hostPlatform.system [ ];
        server = self.lib.server pkgs.stdenv.hostPlatform.system [ ];
      });

      # Needs KVM in the builder. Where that has none, run it as a user who may use KVM:
      # nix build .#checks.x86_64-linux.hypervisor.driver && result/bin/nixos-test-driver
      checks = each (pkgs: {
        hypervisor = pkgs.testers.runNixOSTest (import ./nix/test.nix { inherit self pkgs; });
      });
    };
}
