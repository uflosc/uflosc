# SPDX-License-Identifier: AGPL-3.0-or-later
# A gateway on one disk, for a rented machine that starts with UEFI. Who may in, a module of one's own says
# (`users.users.root.openssh.authorizedKeys.keys`); there is no password.
{ lib, ... }:

{
  imports = [ ./metal.nix ./update.nix ];

  networking.hostName = lib.mkDefault "gateway";
  uflosc.image.espMiB = 1024;
  uflosc.gateway.enable = true;
}
