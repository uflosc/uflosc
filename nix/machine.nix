# SPDX-License-Identifier: AGPL-3.0-or-later
# The agent in a machine with NixOS that no hypervisor of uflosc runs: it reports, and links the machine to its networks.
# The module omaflake/uflosc-machine in omaflake's catalog does the same there; this one is for the tests and for a NixOS
# of one's own.
{ config, lib, pkgs, ... }:

let
  cfg = config.uflosc.machine;
  agent = lib.getExe' cfg.package "uflosc-agent";
in
{
  options.uflosc.machine = {
    enable = lib.mkEnableOption "the agent of uflosc in this machine";
    user = lib.mkOption { type = lib.types.str; description = "Whom it runs as; the keys of the cloud let in as them."; };
    package = lib.mkOption { type = lib.types.package; default = pkgs.callPackage ./package.nix { }; defaultText = "the one of this flake"; description = "The programs."; };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];
    services.openssh.authorizedKeysInHomedir = true;
    systemd.services.uflosc-agent = {
      description = "uflosc agent";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      serviceConfig = { User = cfg.user; ExecStart = "${agent} run"; Restart = "always"; RestartSec = 10; };
    };

    # As root: the link, and the names of the other machines in /etc/hosts – a file for that, not a link into the store.
    environment.etc.hosts.mode = "0644";
    boot.kernelModules = [ "wireguard" ];
    networking.networkmanager.unmanaged = [ "interface-name:uflosc-wg" ];
    systemd.services.uflosc-machine-link = {
      description = "The link of this machine into its networks of uflosc";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      path = [ pkgs.iproute2 pkgs.wireguard-tools ];
      serviceConfig = {
        ExecStart = "${agent} --state ${config.users.users.${cfg.user}.home}/.local/state/uflosc-agent link";
        StateDirectory = "uflosc-machine";
        StateDirectoryMode = "0755";
        Restart = "always";
        RestartSec = 5;
        CapabilityBoundingSet = [ "CAP_NET_ADMIN" "CAP_DAC_READ_SEARCH" ];
        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectHome = "read-only";
        ProtectSystem = true;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };
  };
}
