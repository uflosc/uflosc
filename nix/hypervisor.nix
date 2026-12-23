# SPDX-License-Identifier: AGPL-3.0-or-later
# Makes a machine with NixOS a hypervisor of uflosc: the agent on the host with QEMU and KVM, a network for the virtual
# machines and, unless switched off, the management layer – then this one machine is a whole cloud.
#
# Who runs as whom:
#   uflosc       the management layer; its key and journal in /var/lib/uflosc
#   uflosc-host  the agent on the host; its key in /var/lib/uflosc-host. It may start and stop the units
#                uflosc-vm@…, by a rule of polkit, and nothing else
#   uflosc-vm    QEMU, one unit per machine, which sees the folder of its own machine and no other
{ config, lib, pkgs, ... }:

let
  cfg = config.uflosc.hypervisor;
  bridge = "uflosc0";
  machines = "/var/lib/uflosc-machines";
  agents = "${lib.head (lib.splitString "/" cfg.address)}:18111";
  images = pkgs.linkFarm "uflosc-images" cfg.images;
  host = lib.getExe' cfg.package "uflosc-host";
  environment = {
    UFLOSC_IMAGES = "${images}";
    UFLOSC_MACHINES = machines;
    UFLOSC_FIRMWARE = "${pkgs.qemu_kvm}/share/qemu";
  };
  # The machine's card on the bridge, called as `tap` in crates/uflosc-host/src/hypervisor.rs says.
  card = pkgs.writeShellScript "uflosc-vm-card" ''
    set -eu
    card="vm-''${2:0:12}"
    ${pkgs.iproute2}/bin/ip link del "$card" 2>/dev/null || true
    if [ "$1" = add ]; then
      ${pkgs.iproute2}/bin/ip tuntap add dev "$card" mode tap user uflosc-vm
      ${pkgs.iproute2}/bin/ip link set "$card" master ${bridge} up
    fi
  '';
  # What none of the services needs.
  hardened = {
    CapabilityBoundingSet = "";
    LockPersonality = true;
    NoNewPrivileges = true;
    PrivateTmp = true;
    ProtectClock = true;
    ProtectControlGroups = true;
    ProtectHome = true;
    ProtectHostname = true;
    ProtectKernelLogs = true;
    ProtectKernelModules = true;
    ProtectKernelTunables = true;
    ProtectProc = "invisible";
    ProtectSystem = "strict";
    RestrictNamespaces = true;
    RestrictRealtime = true;
    RestrictSUIDSGID = true;
    SystemCallArchitectures = "native";
    UMask = "0007";
  };
in
{
  options.uflosc.hypervisor = {
    enable = lib.mkEnableOption "uflosc as the hypervisor of this machine";
    source = lib.mkOption {
      type = lib.types.path;
      internal = true;
      description = "The source of uflosc.";
    };
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage "${cfg.source}/nix/package.nix" { };
      defaultText = "the one of this flake";
      description = "The programs of uflosc.";
    };
    managementLayer = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Whether the management layer runs here too. The designer then answers on 127.0.0.1:18110, without a login: whoever
        has an account on this machine is the admin. Without it, `uflosc-host join` takes an invite.
      '';
    };
    images = lib.mkOption {
      type = lib.types.attrsOf lib.types.path;
      default = { };
      description = "The images machines can be made from, by name, such as `uflosc.nixos.minimal`.";
    };
    address = lib.mkOption {
      type = lib.types.str;
      default = "10.200.0.1/24";
      description = "The address of this machine in the network of its virtual machines, which get theirs from it.";
    };
  };

  config = lib.mkIf cfg.enable {
    # The module of KVM for its processor the system finds itself.
    boot.kernelModules = [ "tun" ];

    users.groups = lib.genAttrs [ "uflosc" "uflosc-machines" ] (_: { });
    users.users =
      let
        user = group: { isSystemUser = true; inherit group; };
      in
      {
        uflosc = user "uflosc";
        uflosc-host = user "uflosc-machines";
        uflosc-vm = user "uflosc-machines" // { extraGroups = [ "kvm" ]; };
      };

    # The group may do what the owner may, in everything made below.
    systemd.tmpfiles.settings.uflosc.${machines}.d = {
      user = "uflosc-host";
      group = "uflosc-machines";
      mode = "2770";
    };

    # The machines are behind this one (NAT) and reach each other. OPEN: the networks of the plan, and WireGuard.
    systemd.network = {
      enable = true;
      netdevs."40-${bridge}".netdevConfig = { Name = bridge; Kind = "bridge"; };
      networks."40-${bridge}" = {
        matchConfig.Name = bridge;
        networkConfig = {
          Address = cfg.address;
          ConfigureWithoutCarrier = true;
          DHCPServer = true;
          IPMasquerade = "ipv4";
          LinkLocalAddressing = "no";
        };
        linkConfig.RequiredForOnline = false;
      };
      networks."40-uflosc-vm" = {
        matchConfig.Name = "vm-*";
        linkConfig.Unmanaged = true;
      };
    };
    networking.firewall.interfaces.${bridge} = {
      allowedUDPPorts = [ 67 ];
      allowedTCPPorts = lib.mkIf cfg.managementLayer [ 18111 ];
    };

    systemd.services.uflosc = lib.mkIf cfg.managementLayer {
      description = "uflosc, the management layer";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      serviceConfig = hardened // {
        User = "uflosc";
        StateDirectory = "uflosc";
        StateDirectoryMode = "0700";
        ExecStart = "${lib.getExe cfg.package} serve --data /var/lib/uflosc --agents ${agents}";
        # Until the network of the machines has its address.
        Restart = "always";
        RestartSec = 2;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
      };
    };

    systemd.services.uflosc-host = {
      description = "uflosc, the agent on this host";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "uflosc.service" "polkit.service" ];
      unitConfig.ConditionPathExists = lib.mkIf (!cfg.managementLayer) "/var/lib/uflosc-host/host.json";
      path = [ pkgs.qemu_kvm config.systemd.package ];
      inherit environment;
      serviceConfig = hardened // {
        User = "uflosc-host";
        Group = "uflosc-machines";
        StateDirectory = "uflosc-host";
        StateDirectoryMode = "0700";
        ReadWritePaths = [ machines ];
        ExecStartPre = lib.mkIf cfg.managementLayer "${host} --state /var/lib/uflosc-host join --here";
        ExecStart = "${host} --state /var/lib/uflosc-host run --hypervisor";
        Restart = "always";
        RestartSec = 2;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
      };
    };

    # A machine. It goes on when the agent or the system is replaced, and is shut down with the host.
    systemd.services."uflosc-vm@" = {
      description = "Virtual machine %i of uflosc";
      after = [ "network.target" ];
      restartIfChanged = false;
      path = [ pkgs.qemu_kvm ];
      inherit environment;
      serviceConfig = hardened // {
        Type = "exec";
        User = "uflosc-vm";
        Group = "uflosc-machines";
        Slice = "uflosc-machines.slice";
        RuntimeDirectory = "uflosc-vm/%i";
        RuntimeDirectoryMode = "0750";
        TemporaryFileSystem = "/var/lib:ro";
        BindPaths = "${machines}/%i";
        ExecStartPre = "+${card} add %i";
        ExecStart = "${host} vm run --run /run/uflosc-vm/%i %i";
        ExecStartPost = "${host} vm wait --run /run/uflosc-vm/%i";
        ExecStop = "${host} vm off --run /run/uflosc-vm/%i";
        ExecStopPost = "+${card} del %i";
        # How long a machine may take to shut down before it is cut off.
        TimeoutStopSec = 120;
        DevicePolicy = "closed";
        DeviceAllow = [ "/dev/kvm rw" "/dev/net/tun rw" ];
        IPAddressDeny = "any";
        RestrictAddressFamilies = [ "AF_UNIX" ];
      };
    };

    systemd.services.uflosc-resume = {
      description = "Starts the virtual machines of uflosc that should run";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "polkit.service" ];
      restartIfChanged = false;
      path = [ config.systemd.package ];
      inherit environment;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        User = "uflosc-host";
        Group = "uflosc-machines";
        ExecStart = "${host} vm resume";
      };
    };

    security.polkit.enable = true;
    security.polkit.extraConfig = ''
      polkit.addRule(function(action, subject) {
        if (action.id == "org.freedesktop.systemd1.manage-units" && subject.user == "uflosc-host"
            && /^uflosc-vm@[0-9a-f]+\.service$/.test(action.lookup("unit"))
            && ["start", "stop"].indexOf(action.lookup("verb")) >= 0) {
          return polkit.Result.YES;
        }
      });
    '';

    environment.systemPackages = [ cfg.package ];
  };
}
