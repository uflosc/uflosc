# SPDX-License-Identifier: AGPL-3.0-or-later
# uflosc for Nix: the programs, the NixOS module that makes a machine a hypervisor, and its images. Built on a Linux
# host; images need no KVM to be built.
{
  description = "One way to run every machine and every cloud";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  # For the test of the login only: the provider, in the version its crates have in Cargo.toml.
  inputs.kernoid.url = "github:kernoid/kernoid/v0.14.1";

  outputs =
    { self, kernoid, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      systems = [ "x86_64-linux" "aarch64-linux" "riscv64-linux" ];
      each = make: lib.genAttrs systems (system: make nixpkgs.legacyPackages.${system});
      # A system of NixOS as an image (nix/image.nix), with modules of one's own.
      system = platform: modules: lib.nixosSystem { modules = [ { nixpkgs.hostPlatform = platform; } ./nix/image.nix ] ++ modules; };
    in
    {
      # `uflosc.hypervisor.enable` makes a machine a hypervisor, `uflosc.gateway.enable` a gateway between hosts.
      nixosModules.hypervisor = {
        imports = [ ./nix/hypervisor.nix ./nix/link.nix ];
        uflosc.hypervisor.source = self;
      };

      # `uflosc.machine.enable` puts the agent into a machine that no hypervisor of uflosc runs.
      nixosModules.machine = ./nix/machine.nix;

      lib = {
        # An image machines are made from: `guest "x86_64-linux" [ modules ]`. Each of these is built for another
        # architecture than the builder's with the module `{ nixpkgs.buildPlatform = "x86_64-linux"; }`.
        # Its `nixos` is the system in it, for nixosConfigurations: a machine made from the image is updated with that.
        guest = platform: modules:
          let nixos = system platform ([ ./nix/guest.nix ] ++ modules);
          in nixos.config.system.build.uflosc-image // { inherit nixos; };
        # A hypervisor with the management layer: `server "x86_64-linux" [ modules ]`, a system for nixosConfigurations.
        # In its config.system.build are uflosc-image, its disk, and uflosc-installer, a stick that writes that disk.
        server = platform: modules: system platform ([ self.nixosModules.hypervisor ./nix/server.nix { _module.args = { inherit (self.lib) guest installerWith; }; } ] ++ modules);
        # A gateway between hosts, for a rented machine: a system for nixosConfigurations, with uflosc-image as above.
        gateway = platform: modules: system platform ([ self.nixosModules.hypervisor ./nix/gateway.nix ] ++ modules);
        installer = platform: server: self.lib.installerWith platform server [ ];
        installerWith = platform: server: modules: (system platform ([ ./nix/installer.nix { _module.args = { inherit server; }; } ] ++ modules)).config.system.build.uflosc-image;
      };

      packages = each (pkgs: {
        default = pkgs.callPackage ./nix/package.nix { };
        guest = self.lib.guest pkgs.stdenv.hostPlatform.system [ ];
        server = (self.lib.server pkgs.stdenv.hostPlatform.system [ ]).config.system.build.uflosc-image;
      });

      # Needs KVM in the builder. Where that has none, run it as a user who may use KVM:
      # nix build .#checks.x86_64-linux.hypervisor.driver && result/bin/nixos-test-driver
      checks = each (pkgs: {
        # Only evaluates, and needs no KVM.
        modules = import ./nix/test-modules.nix { inherit self pkgs; };
        closed = pkgs.testers.runNixOSTest (import ./nix/test-closed.nix { inherit self pkgs; });
        outside = pkgs.testers.runNixOSTest (import ./nix/test-outside.nix { inherit self pkgs; });
        hypervisor = pkgs.testers.runNixOSTest (import ./nix/test.nix { inherit self pkgs; });
        installer = pkgs.testers.runNixOSTest (import ./nix/test-installer.nix { inherit self pkgs; });
        link = pkgs.testers.runNixOSTest (import ./nix/test-link.nix { inherit self pkgs; });
        dns = pkgs.testers.runNixOSTest (import ./nix/test-dns.nix { inherit self pkgs; });
        transfer = pkgs.testers.runNixOSTest (import ./nix/test-transfer.nix { inherit self pkgs; });
        copies = pkgs.testers.runNixOSTest (import ./nix/test-copies.nix { inherit self pkgs; });
        dyndns = pkgs.testers.runNixOSTest (import ./nix/test-dyndns.nix { inherit self pkgs; });
        announce = pkgs.testers.runNixOSTest (import ./nix/test-announce.nix { inherit self pkgs; });
        changing = pkgs.testers.runNixOSTest (import ./nix/test-changing.nix { inherit self pkgs; });
        leaving = pkgs.testers.runNixOSTest (import ./nix/test-leaving.nix { inherit self pkgs; });
        networkd = pkgs.testers.runNixOSTest (import ./nix/test-networkd.nix { inherit self pkgs; });
        machine = pkgs.testers.runNixOSTest (import ./nix/test-machine.nix { inherit self pkgs; });
        arm64 = pkgs.testers.runNixOSTest (import ./nix/test-emulated.nix { inherit self pkgs; arch = "aarch64"; });
        riscv64 = pkgs.testers.runNixOSTest (import ./nix/test-emulated.nix { inherit self pkgs; arch = "riscv64"; });
        network = pkgs.testers.runNixOSTest (import ./nix/test-network.nix { inherit self pkgs; });
        update = pkgs.testers.runNixOSTest (import ./nix/test-update.nix { inherit self pkgs; });
      } // lib.optionalAttrs (kernoid.packages ? ${pkgs.stdenv.hostPlatform.system}) {
        # With a kernoid, which has no package for riscv64-linux.
        login = pkgs.testers.runNixOSTest (import ./nix/test-login.nix { inherit self kernoid pkgs; });
        proxy = pkgs.testers.runNixOSTest (import ./nix/test-proxy.nix { inherit self kernoid pkgs; });
        vpn = pkgs.testers.runNixOSTest (import ./nix/test-vpn.nix { inherit self kernoid pkgs; });
      });
    };
}
