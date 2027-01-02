# SPDX-License-Identifier: AGPL-3.0-or-later
# What the flake gives out, evaluated and not built: the image of a machine brings along the system for its updates, and a
# hypervisor is refused when it is built, not when a machine is made, if an image has a name that is no recipe's.
{ self, pkgs }:

let
  inherit (pkgs) lib;
  platform = pkgs.stdenv.hostPlatform.system;
  guest = self.lib.guest platform [ { networking.hostName = "web"; } ];
  withPasswords = self.lib.guest platform [ { services.openssh.settings.PasswordAuthentication = lib.mkForce true; } ];
  lenient = guest: lib.hasInfix "PerSourcePenalties no" guest.nixos.config.services.openssh.extraConfig;
  refused = name:
    let
      server = self.lib.server platform [ { uflosc.hypervisor.images = { "uflosc.nixos.minimal" = guest; ${name} = guest; }; } ];
      about = lib.filter (one: !one.assertion && lib.hasInfix "uflosc.hypervisor.images" one.message) server.config.assertions;
    in
    about != [ ];
in
assert guest.nixos.config.networking.hostName == "web";
assert guest.drvPath == guest.nixos.config.system.build.uflosc-image.drvPath;
assert lenient guest && !lenient withPasswords;
assert lib.isDerivation guest.nixos.config.system.build.toplevel;
assert lib.all (name: !refused name) [ "you.nixos.web" "you.nixos.web.small" "you.nixos.web-2_b@1" ];
assert lib.all refused [ "web" "nixos.web" "you..web" "you.nixos." "you.nixos.my web" "you.nixos.a/b" "you.nixos.${lib.fixedWidthString 200 "a" ""}" ];
pkgs.writeText "uflosc-modules" "as they should be"
