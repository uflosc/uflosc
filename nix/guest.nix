# SPDX-License-Identifier: AGPL-3.0-or-later
# A small NixOS as a virtual machine: SSH for the keys the plan names, which come from the hypervisor at the first start
# (systemd-tmpfiles, credential ssh.authorized_keys.root). No password works anywhere; its serial
# console is logged in already.
{ config, lib, modulesPath, pkgs, ... }:

let
  serial = if pkgs.stdenv.hostPlatform.isAarch64 then "ttyAMA0" else "ttyS0";
in
{
  imports = [ "${modulesPath}/profiles/qemu-guest.nix" "${modulesPath}/profiles/minimal.nix" ];

  system.stateVersion = "26.11";
  boot.kernelParams = [ "console=${serial}" ];
  boot.loader.timeout = 0;
  networking = { hostName = lib.mkDefault ""; useNetworkd = true; useDHCP = true; };
  # Root without a password, on this line only and no other terminal (services.getty.autologinUser would be all of them): uflosc
  # lets only admins there.
  systemd.services."serial-getty@${serial}" = {
    overrideStrategy = "asDropin";
    serviceConfig.ExecStart = [
      ""
      "${lib.getExe' pkgs.util-linux "agetty"} --login-program ${config.services.getty.loginProgram} --autologin root --keep-baud %I 115200,57600,38400,9600 $TERM"
    ];
  };
  # So that the other machines of a network answer to their plain names.
  systemd.network.networks."99-ethernet-default-dhcp".dhcpV4Config.UseDomains = true;
  services.openssh = {
    enable = true;
    settings = {
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
      PermitRootLogin = "prohibit-password";
    };
    # Whoever comes through a port of a host has the address of that host: sshd's penalty for a few wrong keys would keep out
    # everybody. Only while there is no password to be guessed; `settings.PerSourcePenalties` comes first and counts.
    extraConfig = let inherit (config.services.openssh) settings; in
      lib.mkIf (settings.PasswordAuthentication == false && settings.KbdInteractiveAuthentication == false)
        (lib.mkBefore "PerSourcePenalties no");
  };
}
