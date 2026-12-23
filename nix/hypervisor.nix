# SPDX-License-Identifier: AGPL-3.0-or-later
# Makes a machine with NixOS a hypervisor of uflosc: the agent on the host with QEMU and KVM, a network for the virtual
# machines and, unless switched off, the management layer – then this one machine is a whole cloud.
#
# Who runs as whom:
#   uflosc       the management layer; its key and journal in /var/lib/uflosc
#   uflosc-host  the agent on the host; its key in /var/lib/uflosc-host. It may start and stop the units
#                uflosc-vm@… and uflosc-net@…, by a rule of polkit, and nothing else
#   uflosc-vm    QEMU, one unit per machine, which sees the folder of its own machine and no other
#   uflosc-net   dnsmasq, one unit per network of the plan: addresses and names
{ config, lib, pkgs, ... }:

let
  cfg = config.uflosc.hypervisor;
  bridge = "uflosc0";
  machines = "/var/lib/uflosc-machines";
  networks = "/var/lib/uflosc-networks";
  agents = "${lib.head (lib.splitString "/" cfg.address)}:18111";
  images = pkgs.linkFarm "uflosc-images" cfg.images;
  host = lib.getExe' cfg.package "uflosc-host";
  environment = {
    UFLOSC_IMAGES = "${images}";
    UFLOSC_MACHINES = machines;
    UFLOSC_NETWORKS = networks;
    UFLOSC_FIRMWARE = "${pkgs.qemu_kvm}/share/qemu";
  };
  # Keeps the networks apart, whatever else filters here: a table of its own, replaced as a whole. The names of the bridges
  # are those of crates/uflosc-host/src/network.rs.
  rules = pkgs.writeText "uflosc.nft" ''
    table inet uflosc
    delete table inet uflosc
    table inet uflosc {
      chain forward {
        type filter hook forward priority filter - 10; policy accept;
        # Answers from the outside. Nobody else gets in, and nobody gets from one network into another.
        oifname "${bridge}" jump into
        oifname "un-*" jump into
      }
      chain into {
        iifname "${bridge}" drop
        iifname "un-*" drop
        ct state established,related accept
        drop
      }
      chain input {
        type filter hook input priority filter - 10; policy accept;
        # A network answers for its own names only to its own machines.
        iifname "un-*" meta l4proto { tcp, udp } th dport 53 fib daddr . iif type != local drop
      }
      chain outside {
        type nat hook postrouting priority srcnat; policy accept;
        iifname "un-*" oifname != "un-*" masquerade
      }
    }
  '';
  separate = "+${lib.getExe pkgs.nftables} -f ${rules}";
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
      description = "The address of this machine for virtual machines that are in no network of the plan; they get theirs from it.";
    };
  };

  config = lib.mkIf cfg.enable {
    # The module of KVM for its processor the system finds itself.
    boot.kernelModules = [ "tun" ];

    users.groups = lib.genAttrs [ "uflosc" "uflosc-machines" "uflosc-net" ] (_: { });
    users.users =
      let
        user = group: { isSystemUser = true; inherit group; };
      in
      {
        uflosc = user "uflosc";
        uflosc-host = user "uflosc-machines";
        uflosc-net = user "uflosc-net";
        uflosc-vm = user "uflosc-machines" // { extraGroups = [ "kvm" ]; };
      };

    # The group may do what the owner may, in everything made below.
    systemd.tmpfiles.settings.uflosc.${machines}.d = {
      user = "uflosc-host";
      group = "uflosc-machines";
      mode = "2770";
    };
    systemd.tmpfiles.settings.uflosc.${networks}.d = {
      user = "uflosc-host";
      group = "uflosc-net";
      mode = "2750";
    };

    # All machines are behind this one (NAT). This bridge is for those without a network, each for itself; the others have
    # the bridges uflosc-net@ makes. OPEN: networks across hosts, with WireGuard.
    boot.kernel.sysctl."net.ipv4.conf.all.forwarding" = lib.mkOverride 98 true;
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
        matchConfig.Name = "vm-* v[1-9]-* un-*";
        linkConfig.Unmanaged = true;
      };
    };
    networking.firewall.interfaces = {
      ${bridge} = {
        allowedUDPPorts = [ 67 ];
        allowedTCPPorts = lib.mkIf cfg.managementLayer [ 18111 ];
      };
      # "All that begin with", as the firewall in use writes it.
      ${if config.networking.nftables.enable then "un-*" else "un-+"} = {
        allowedUDPPorts = [ 53 67 ];
        allowedTCPPorts = [ 53 ] ++ lib.optional cfg.managementLayer 18111;
      };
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
      path = [ pkgs.iproute2 pkgs.qemu_kvm config.systemd.package ];
      inherit environment;
      serviceConfig = hardened // {
        User = "uflosc-host";
        Group = "uflosc-machines";
        StateDirectory = "uflosc-host";
        StateDirectoryMode = "0700";
        ReadWritePaths = [ machines networks ];
        ExecStartPre = lib.mkIf cfg.managementLayer "${host} --state /var/lib/uflosc-host join --here";
        ExecStart = "${host} --state /var/lib/uflosc-host run --hypervisor";
        Restart = "always";
        RestartSec = 2;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # A network of the plan. Its bridge stays until the agent gives it up, so this may be restarted at any time.
    systemd.services."uflosc-net@" = {
      description = "Network %i of uflosc";
      after = [ "network.target" ];
      path = [ pkgs.dnsmasq pkgs.iproute2 ];
      inherit environment;
      serviceConfig = hardened // {
        Type = "exec";
        User = "uflosc-net";
        Group = "uflosc-net";
        ExecStartPre = [ separate "+${host} net up %i" ];
        ExecStart = "${host} net run %i";
        ExecStopPost = "+${host} net down %i";
        Restart = "on-failure";
        RestartSec = 2;
        AmbientCapabilities = [ "CAP_NET_ADMIN" "CAP_NET_BIND_SERVICE" "CAP_NET_RAW" ];
        CapabilityBoundingSet = [ "CAP_NET_ADMIN" "CAP_NET_BIND_SERVICE" "CAP_NET_RAW" ];
        InaccessiblePaths = machines;
        PrivateDevices = true;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # A machine. It goes on when the agent or the system is replaced, and is shut down with the host.
    systemd.services."uflosc-vm@" = {
      description = "Virtual machine %i of uflosc";
      after = [ "network.target" ];
      restartIfChanged = false;
      path = [ pkgs.iproute2 pkgs.qemu_kvm ];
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
        ExecStartPre = [ separate "+${host} vm plug %i uflosc-vm" ];
        ExecStart = "${host} vm run --run /run/uflosc-vm/%i %i";
        ExecStartPost = "${host} vm wait --run /run/uflosc-vm/%i";
        ExecStop = "${host} vm off --run /run/uflosc-vm/%i";
        ExecStopPost = "+${host} vm unplug %i";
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
            && /^uflosc-(vm|net)@[0-9a-f]+\.service$/.test(action.lookup("unit"))
            && ["start", "stop", "restart"].indexOf(action.lookup("verb")) >= 0) {
          return polkit.Result.YES;
        }
      });
    '';

    environment.systemPackages = [ cfg.package ];
  };
}
