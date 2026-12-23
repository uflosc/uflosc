# SPDX-License-Identifier: AGPL-3.0-or-later
# A whole cloud on one disk: NixOS as the hypervisor, with the management layer. Who may in, a module of one's own says
# (`users.users.root.openssh.authorizedKeys.keys`); there is no password.
{ config, guest, installer, lib, pkgs, ... }:

let
  platform = pkgs.stdenv.hostPlatform.system;
in
{
  imports = [ ./metal.nix ./update.nix ];

  networking.hostName = lib.mkDefault "uflosc";
  uflosc.image.espMiB = 1024;
  uflosc.hypervisor = {
    enable = true;
    images."uflosc.nixos.minimal" = lib.mkDefault (guest platform [ ]);
  };

  # The stick that writes this system to the disk of a bare machine.
  system.build.uflosc-installer = installer platform config;
}
