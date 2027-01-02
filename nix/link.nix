# SPDX-License-Identifier: AGPL-3.0-or-later
# What a hypervisor and a gateway have in common: the link to the other hosts with WireGuard, and the firewall that keeps
# the networks apart. A gateway is a machine everybody reaches, such as a rented one. It runs no virtual machines and passes
# on between hosts that cannot reach each other; what it passes on it could read.
{ config, lib, pkgs, ... }:

let
  hypervisor = config.uflosc.hypervisor;
  gateway = config.uflosc.gateway;
  cfg = config.uflosc.link;
  host = lib.getExe' hypervisor.package "uflosc-host";
  caddy = lib.getExe pkgs.caddy;
  # Its build for another architecture does not find the generator for dnstap, which nobody here uses.
  nsd = if pkgs.stdenv.hostPlatform.isRiscV then pkgs.nsd.override { withDnstap = false; } else pkgs.nsd;
  here = hypervisor.enable && hypervisor.managementLayer;
  networks = "/var/lib/uflosc-networks";
  keys = "/var/lib/uflosc-link";
  # Keys for fetching zones: the agent writes them, the name server reads them, and nobody else.
  secrets = "/var/lib/uflosc-secrets";
  # Devices of people, and what they find: crates/uflosc-core/src/vpn.rs.
  devices = { all = "10.202.0.0/16"; names = "10.202.0.1"; designer = "10.202.0.2"; };
  # lego calls one program with what it wants to be said in DNS.
  challenge = pkgs.writeShellScript "uflosc-challenge" ''exec ${host} challenge "$1" "$2" "$3"'';
  # A mark on what goes to a port that leads to a machine: one bit nobody else uses.
  led = "0x1000000";
  # The ports this host offers itself: no plan takes them. What else listens here keeps its port too, but only once it runs.
  reserved = lib.unique (config.networking.firewall.allowedTCPPorts ++ lib.optionals config.services.openssh.enable config.services.openssh.ports);
  # The names are those of crates/uflosc-host/src/network.rs, link.rs and rules.rs. Loading it again replaces the rules and
  # leaves the sets and the chains `allowed` and `leaves` as they are: which addresses belong to which open network, which gateway may reach
  # which port of a machine, which machines link themselves to this host (`roaming`) into which open networks (`inside`), which
  # leave for the internet through another host (`leaving`) or from others through this one (`let_out`), what is not the internet (`near`),
  # what rules allow (`allowed`), and which networks let their machines out of the cloud (`leaves`), `uflosc-host` says.
  rules = pkgs.writeText "uflosc.nft" ''
    table inet uflosc {
      set here { type ifname . ipv4_addr; flags interval; }
      set doors { type ipv4_addr . ipv4_addr . inet_service; }
      chain forward { type filter hook forward priority filter - 10; policy accept; }
      set roaming { type ipv4_addr; }
      set inside { type ipv4_addr . ipv4_addr; flags interval; }
      set passing { type cgroupsv2; }
      set leaving { type ipv4_addr; }
      set let_out { type ipv4_addr; }
      set near { type ipv4_addr; flags interval; }
      chain into { }
      chain between { }
      chain allowed { }
      chain leaves { }
      chain asks { }
      chain across { }
      chain away { }
      chain roams { }
      chain people { }
      chain input { type filter hook input priority filter - 10; policy accept; }
      chain home { type nat hook prerouting priority dstnat; policy accept; }
      chain self { type nat hook output priority dstnat; policy accept; }
      chain outside { type nat hook postrouting priority srcnat; policy accept; }
    }
    flush chain inet uflosc forward
    flush chain inet uflosc into
    flush chain inet uflosc between
    flush chain inet uflosc across
    flush chain inet uflosc away
    flush chain inet uflosc roams
    flush chain inet uflosc people
    flush chain inet uflosc asks
    flush chain inet uflosc input
    flush chain inet uflosc home
    flush chain inet uflosc self
    flush chain inet uflosc outside
    table inet uflosc {
      chain forward {
        # The way between hosts takes smaller packets than a cable.
        iifname "uflosc-wg" tcp flags syn tcp option maxseg size set rt mtu
        oifname "uflosc-wg" tcp flags syn tcp option maxseg size set rt mtu
        ip saddr ${devices.all} jump people
        ip daddr ${devices.all} jump people
        iifname "uflosc-wg" ip saddr @roaming jump roams
        oifname "uflosc-wg" ip daddr @roaming jump roams
        # Nobody comes from behind the link whose address is somewhere else: a gateway that machines leave through may say
        # anything, and only answers to them count.
        iifname "uflosc-wg" ct direction original fib saddr . iif oif missing drop
        # A machine that leaves through another host does not leave from here, also while there is no way.
        iifname "un-*" oifname != { "un-*", "uflosc0", "uflosc-wg" } ip saddr @leaving ip daddr != @near drop
        iifname "un-*" oifname "uflosc-wg" ip saddr @leaving ip daddr != @near goto away
        iifname "un-*" oifname != "un-*" oifname != "uflosc0" oifname != "uflosc-wg" jump leaves
        oifname "uflosc0" jump into
        oifname "un-*" jump into
        oifname "uflosc-wg" jump across
        # Another host is no way to the outside of this one, but for the machines the plan lets out here, and to the internet
        # only: what is around this host is not theirs.
        iifname "uflosc-wg" ip saddr @let_out ip daddr != @near accept
        iifname "uflosc-wg" drop
      }
      # To a machine: from its own network on another host, from a gateway to a web address, from anywhere where a rule allows
      # it, and answers from the outside. Nobody else gets in.
      chain into {
        iifname "uflosc-wg" oifname . ip saddr @here accept
        iifname "uflosc-wg" oifname "un-*" ip saddr . ip daddr . tcp dport @doors accept
        iifname "uflosc0" drop
        iifname { "un-*", "uflosc-wg" } jump between
        ct state established,related accept
        drop
      }
      # From one network into another, or within a closed one, whose machines reach each other through this host only. In an open
      # one they do not have to, but may still while it is being opened. What a rule allows, `uflosc-host` writes into `allowed`,
      # and it is asked for every packet: a rule taken back ends what goes on. Between hosts, both ask.
      chain between {
        iifname . ip saddr @here iifname . ip daddr @here accept
        ct direction original jump allowed
        ct direction reply ct state established,related accept
        drop
      }
      # From and to a machine that links itself to this host. It is no host and not trusted like one: only its own open networks,
      # what a gateway passes on to its web addresses, and answers – for those the chains after this one count as well – and what
      # a rule allows.
      chain roams {
        ip saddr . ip daddr @inside return
        ip saddr . ip daddr . tcp dport @doors return
        ct direction reply ct state established,related return
        ct direction original jump allowed
        drop
      }
      # From and to a device of somebody: to the designer, where a rule allows it, and answers. Nobody begins to talk to one, and
      # nobody else gets to the designer there. Devices come over the link, and from nowhere else.
      chain people {
        iifname != "uflosc-wg" ip saddr ${devices.all} drop
        ct direction reply ct state established,related return
        ip saddr ${devices.all} ip daddr ${devices.designer} tcp dport { 80, 443 } return
        ct direction original jump allowed
        drop
      }
      # To another host: from a machine to its own network, where a rule allows it or as an answer, and what this host passes on.
      chain across {
        iifname "uflosc-wg" accept
        iifname "un-*" jump between
        ip daddr @let_out ct direction reply ct state established,related accept
        drop
      }
      # To the internet through another host: as far as its network lets it out at all.
      chain away {
        jump leaves
        accept
      }
      # From a machine to this host itself. Its network, and the management layer for the agent in it, everybody has; all else is
      # as far away as what is outside. `uflosc-host` writes `leaves`: a network it does not let out does not come back from it.
      # Before the cloud said anything it is empty, and all comes back.
      chain asks {
        ct direction reply ct state established,related return
        meta l4proto { tcp, udp } th dport 53 fib daddr . iif type local return
        udp dport 67 return
        icmp type echo-request fib daddr . iif type local return
        tcp dport 18111 fib daddr type local return
        jump leaves
      }
      chain input {
        iifname "uflosc-wg" fib saddr . iif oif missing drop
        # This host itself is nothing for a machine that links itself to it, but for its answers.
        iifname "uflosc-wg" ip saddr @roaming ct direction original drop
        # A device finds names at the host it links itself to, and the designer at the one that has it. Nothing else is here for
        # it, and nobody else gets to those two.
        iifname != { "lo", "uflosc-wg" } ip saddr ${devices.all} drop
        iifname != "lo" ip daddr ${devices.all} ip saddr != ${devices.all} drop
        ip saddr ${devices.all} ip daddr ${devices.names} meta l4proto { tcp, udp } th dport 53 accept
        ip saddr ${devices.all} ip daddr ${devices.designer} tcp dport { 80, 443 } accept
        iifname "uflosc-wg" ip saddr ${devices.all} ct direction original drop
        # A network answers for its own names only to its own machines.
        iifname "un-*" meta l4proto { tcp, udp } th dport 53 fib daddr . iif type != local drop
        iifname "un-*" jump asks
        # To a port that leads to a machine. The firewall after this one lets in what has the mark. It goes by who listens and not
        # by the number: a port that something else here has stays as closed as it was.
        meta l4proto tcp socket cgroupv2 level 2 @passing meta mark set meta mark or ${led}
      }
      chain home {
        ${lib.optionalString here ''iifname "uflosc-wg" tcp dport { 18111, 18112 } fib daddr type local dnat ip to ${lib.head (lib.splitString "/" hypervisor.address)}''}
        ${lib.optionalString (here && hypervisor.agentsUrl != null) ''iifname != "uflosc-wg" tcp dport 18111 fib daddr type local dnat ip to ${lib.head (lib.splitString "/" hypervisor.address)}''}
      }
      # The agent on this host takes the same address, and so does whoever passes on what devices report.
      chain self {
        ${lib.optionalString here ''tcp dport 18112 fib daddr type local dnat ip to ${lib.head (lib.splitString "/" hypervisor.address)}''}
        ${lib.optionalString (here && hypervisor.agentsUrl != null) ''tcp dport 18111 fib daddr type local dnat ip to ${lib.head (lib.splitString "/" hypervisor.address)}''}
      }
      chain outside {
        iifname "un-*" oifname != { "uflosc-wg" } oifname != "un-*" masquerade
        iifname "uflosc-wg" ip saddr @let_out oifname != { "un-*", "uflosc0", "uflosc-wg" } masquerade
      }
    }
  '';
  join = pkgs.writeShellApplication {
    name = "uflosc-join";
    runtimeInputs = [ config.systemd.package pkgs.util-linux ];
    text = ''
      # Lets this machine join a cloud; the invite is read from standard input.
      if [ "$(id -u)" != 0 ]; then echo "Only root may do this." >&2; exit 1; fi
      echo "Paste the invite and press Enter, then Ctrl-D:" >&2
      install -d -o uflosc-host -g uflosc-machines -m 0700 /var/lib/uflosc-host
      runuser -u uflosc-host -- env ${lib.concatStringsSep " " (lib.mapAttrsToList (name: value: "${name}=${value}") cfg.environment)} \
        ${host} --state /var/lib/uflosc-host join
      systemctl restart uflosc-host
    '';
  };
in
{
  options.uflosc = {
    ways.authority = lib.mkOption {
      type = lib.types.str;
      default = "https://acme-v02.api.letsencrypt.org/directory";
      description = ''
        Who makes the certificates for the web addresses this host takes requests for: the directory of a service that speaks
        ACME, or `internal` for certificates nobody else trusts. Taking such an address in accepts the terms of that service.
      '';
    };
    gateway.enable = lib.mkEnableOption "uflosc as a gateway between hosts: it runs no virtual machines";
    link = {
      separate = lib.mkOption { type = lib.types.str; internal = true; description = "The command that loads the firewall."; };
      environment = lib.mkOption { type = lib.types.attrsOf lib.types.str; internal = true; description = "Where the agent finds things."; };
    };
  };

  config = lib.mkIf (hypervisor.enable || gateway.enable) {
    assertions = [ { assertion = !(hypervisor.enable && gateway.enable); message = "A hypervisor is linked to the others by itself: it needs no uflosc.gateway."; } ];

    uflosc.link = {
      separate = "+${lib.getExe pkgs.nftables} -f ${rules}";
      environment = { UFLOSC_NETWORKS = networks; UFLOSC_LINK = keys; UFLOSC_SECRETS = secrets; };
    };

    users.groups = lib.genAttrs [ "uflosc-machines" "uflosc-net" "uflosc-secrets" ] (_: { });
    users.users.uflosc-ways = { isSystemUser = true; group = "uflosc-net"; };
    users.users.uflosc-ports = { isSystemUser = true; group = "uflosc-net"; };
    users.users.uflosc-dns = { isSystemUser = true; group = "uflosc-net"; extraGroups = [ "uflosc-secrets" ]; };
    users.users.uflosc-names = { isSystemUser = true; group = "uflosc-net"; };
    users.users.uflosc-host = { isSystemUser = true; group = "uflosc-machines"; extraGroups = [ "uflosc-net" ]; };
    systemd.tmpfiles.settings.uflosc.${networks}.d = {
      user = "uflosc-host";
      group = "uflosc-net";
      mode = "2750";
    };
    systemd.tmpfiles.settings.uflosc.${secrets}.d = {
      user = "uflosc-host";
      group = "uflosc-secrets";
      mode = "2750";
    };

    boot.kernelModules = [ "wireguard" ];
    boot.kernel.sysctl."net.ipv4.conf.all.forwarding" = lib.mkOverride 98 true;
    systemd.network.networks."40-uflosc-wg" = {
      matchConfig.Name = "uflosc-wg";
      linkConfig.Unmanaged = true;
    };
    # WireGuard does not answer whoever has no key.
    networking.firewall.allowedUDPPorts = [ 53 51820 ];
    # Nobody listens here until the plan has a web address or a zone of DNS for this host.
    networking.firewall.allowedTCPPorts = [ 53 80 443 ];
    networking.firewall.interfaces.uflosc-wg.allowedTCPPorts = lib.mkIf here [ 18111 18112 ];
    networking.firewall.extraInputRules = lib.mkIf config.networking.nftables.enable "meta mark and ${led} == ${led} accept";
    networking.firewall.extraCommands = lib.mkIf (!config.networking.nftables.enable) "ip46tables -A nixos-fw -m mark --mark ${led}/${led} -j nixos-fw-accept";

    # The link comes back with the machine, before anybody asks the management layer, and stays when this is stopped.
    systemd.services.uflosc-link = {
      description = "The link of uflosc to other hosts";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      path = [ pkgs.iproute2 pkgs.nftables pkgs.wireguard-tools ];
      inherit (cfg) environment;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        StateDirectory = "uflosc-link";
        StateDirectoryMode = "0755";
        ExecStartPre = cfg.separate;
        ExecStart = "${host} link";
        Restart = "on-failure";
        RestartSec = 10;
        CapabilityBoundingSet = [ "CAP_NET_ADMIN" "CAP_DAC_READ_SEARCH" ];
        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # From where other hosts talk to this one: WireGuard says that to root only. And where they are now that are at a name.
    systemd.services.uflosc-watch = {
      description = "Where the other hosts of uflosc are";
      wantedBy = [ "multi-user.target" ];
      wants = [ "uflosc-link.service" ];
      after = [ "uflosc-link.service" ];
      path = [ pkgs.wireguard-tools ];
      inherit (cfg) environment;
      serviceConfig = {
        DynamicUser = true;
        Group = "uflosc-net";
        RuntimeDirectory = "uflosc-watch";
        # The agent reads there what was seen.
        RuntimeDirectoryMode = "0750";
        ExecStart = "${host} watch";
        Restart = "always";
        RestartSec = 5;
        AmbientCapabilities = "CAP_NET_ADMIN";
        CapabilityBoundingSet = "CAP_NET_ADMIN";
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # The web addresses of the plan that lead through this host.
    systemd.services.uflosc-ways = {
      description = "The web addresses of uflosc";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" "uflosc-link.service" ];
      environment = cfg.environment // { UFLOSC_AUTHORITY = config.uflosc.ways.authority; XDG_DATA_HOME = "/var/lib/uflosc-ways"; };
      serviceConfig = {
        User = "uflosc-ways";
        Group = "uflosc-net";
        StateDirectory = "uflosc-ways";
        StateDirectoryMode = "0700";
        RuntimeDirectory = "uflosc-ways";
        # The agent reads there what is wrong with a certificate.
        RuntimeDirectoryMode = "0750";
        ExecCondition = "${host} ways /run/uflosc-ways/caddy.json";
        ExecStart = "${caddy} run --config /run/uflosc-ways/caddy.json";
        ExecReload = [
          "${host} ways /run/uflosc-ways/caddy.json"
          "${caddy} reload --config /run/uflosc-ways/caddy.json --address unix//run/uflosc-ways/admin.sock"
        ];
        Restart = "on-failure";
        RestartSec = 5;
        AmbientCapabilities = "CAP_NET_BIND_SERVICE";
        CapabilityBoundingSet = "CAP_NET_BIND_SERVICE";
        LimitNOFILE = 1048576;
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # The ports of this host that lead to machines.
    systemd.services.uflosc-ports = {
      description = "The ports of uflosc that lead to machines";
      wantedBy = [ "multi-user.target" ];
      # The firewall has the set `passing` once the link is there. The link starts anew with every new machine: the connections stay.
      wants = [ "network-online.target" "uflosc-link.service" ];
      after = [ "network-online.target" "uflosc-link.service" ];
      environment = cfg.environment // { UFLOSC_RESERVED = lib.concatMapStringsSep "," toString reserved; };
      serviceConfig = {
        User = "uflosc-ports";
        Group = "uflosc-net";
        RuntimeDirectory = "uflosc-ports";
        # The agent reads there which port is taken.
        RuntimeDirectoryMode = "0750";
        ExecStart = "${host} ports";
        NFTSet = "cgroup:inet:uflosc:passing";
        # Whatever the orders say, it is no way to what this host only offers itself.
        IPAddressDeny = "localhost link-local";
        Restart = "on-failure";
        RestartSec = 5;
        AmbientCapabilities = "CAP_NET_BIND_SERVICE";
        CapabilityBoundingSet = "CAP_NET_BIND_SERVICE";
        LimitNOFILE = 1048576;
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" ];
      };
    };

    # The zones of DNS this host answers for.
    systemd.services.uflosc-dns = {
      description = "The zones of DNS of uflosc";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" "uflosc-link.service" ];
      path = [ pkgs.iproute2 ];
      # NSD says when it fetched a zone without saying where on earth.
      environment = cfg.environment // { TZ = "UTC"; };
      serviceConfig = {
        User = "uflosc-dns";
        Group = "uflosc-net";
        RuntimeDirectory = "uflosc-dns";
        # The agent reads there how the zones from elsewhere are.
        RuntimeDirectoryMode = "0750";
        # Those zones, and the socket that could change what NSD does: for this unit alone.
        StateDirectory = "uflosc-dns";
        StateDirectoryMode = "0700";
        ExecCondition = "${host} dns /run/uflosc-dns /var/lib/uflosc-dns";
        ExecStart = "${host} name-server ${lib.getExe' nsd "nsd"} /run/uflosc-dns /var/lib/uflosc-dns";
        # NSD writes what it fetched every few seconds, but not when it ends. Without zones from elsewhere there is nobody to ask.
        ExecStop = pkgs.writeShellScript "uflosc-dns-keep" ''
          ! ${lib.getExe pkgs.gnugrep} -q 'control-enable: yes' /run/uflosc-dns/nsd.conf ||
            ${lib.getExe' nsd "nsd-control"} -c /run/uflosc-dns/nsd.conf write || true
        '';
        Restart = "on-failure";
        RestartSec = 5;
        AmbientCapabilities = "CAP_NET_BIND_SERVICE";
        CapabilityBoundingSet = "CAP_NET_BIND_SERVICE";
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # Names for the devices of people that link themselves to this host.
    systemd.services.uflosc-names = {
      description = "Names for the devices of uflosc";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" "uflosc-link.service" ];
      inherit (cfg) environment;
      serviceConfig = {
        User = "uflosc-names";
        Group = "uflosc-net";
        RuntimeDirectory = "uflosc-names";
        RuntimeDirectoryMode = "0750";
        ExecCondition = "${host} names /run/uflosc-names ${pkgs.dns-root-data}/root.key";
        ExecStart = "${lib.getExe' pkgs.unbound "unbound"} -d -p -c /run/uflosc-names/unbound.conf";
        Restart = "on-failure";
        RestartSec = 5;
        AmbientCapabilities = "CAP_NET_BIND_SERVICE";
        CapabilityBoundingSet = "CAP_NET_BIND_SERVICE";
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        # It asks the kernel which addresses there are.
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # The certificate of the designer for devices, made over DNS: nobody outside reaches that name.
    systemd.services.uflosc-certificate = lib.mkIf here {
      description = "The certificate of the designer of uflosc for devices";
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      environment = cfg.environment // { UFLOSC_AUTHORITY = config.uflosc.ways.authority; };
      serviceConfig = {
        Type = "oneshot";
        User = "uflosc-ways";
        Group = "uflosc-net";
        # The web server reads the key there, as the same user.
        StateDirectory = "uflosc-designer";
        StateDirectoryMode = "0700";
        RuntimeDirectory = "uflosc-designer";
        # The agent reads there what is to be said in DNS, and why there is no certificate, also once this has ended.
        RuntimeDirectoryMode = "0750";
        RuntimeDirectoryPreserve = true;
        ExecStart = "${host} certificate ${lib.getExe pkgs.lego} ${challenge}";
        ExecStartPost = "+${lib.getExe' config.systemd.package "systemctl"} reload-or-restart --no-block uflosc-ways.service";
        # Who makes certificates lets nobody fail often within an hour.
        Restart = "on-failure";
        RestartSec = "15min";
        TimeoutStartSec = "30min";
        CapabilityBoundingSet = "";
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
      };
    };
    systemd.timers.uflosc-certificate = lib.mkIf here {
      wantedBy = [ "timers.target" ];
      timerConfig = { OnCalendar = "daily"; RandomizedDelaySec = "6h"; Persistent = true; };
    };

    # A gateway's agent. That of a hypervisor is in hypervisor.nix.
    systemd.services.uflosc-host = lib.mkIf gateway.enable {
      description = "uflosc, the agent on this gateway";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "uflosc-link.service" "polkit.service" ];
      unitConfig.ConditionPathExists = "/var/lib/uflosc-host/host.json";
      path = [ config.systemd.package ];
      inherit (cfg) environment;
      serviceConfig = {
        User = "uflosc-host";
        Group = "uflosc-machines";
        StateDirectory = "uflosc-host";
        StateDirectoryMode = "0700";
        ReadWritePaths = [ networks secrets ];
        ExecStart = "${host} --state /var/lib/uflosc-host run --gateway";
        Restart = "always";
        RestartSec = 2;
        CapabilityBoundingSet = "";
        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
      };
    };

    security.polkit.enable = true;
    security.polkit.extraConfig = ''
      polkit.addRule(function(action, subject) {
        if (action.id != "org.freedesktop.systemd1.manage-units" || subject.user != "uflosc-host") return;
        var unit = action.lookup("unit"), verb = action.lookup("verb");
        if (unit == "uflosc-link.service" && verb == "restart") return polkit.Result.YES;
        if (unit == "uflosc-dns.service" && (verb == "restart" || verb == "stop")) return polkit.Result.YES;
        if (unit == "uflosc-names.service" && (verb == "restart" || verb == "stop")) return polkit.Result.YES;
        if (unit == "uflosc-certificate.service" && verb == "restart") return polkit.Result.YES;
        if (unit == "uflosc-ports.service" && (verb == "start" || verb == "stop")) return polkit.Result.YES;
        if (unit == "uflosc-ways.service" && (verb == "reload-or-restart" || verb == "stop")) return polkit.Result.YES;
      });
    '';

    environment.systemPackages = [ hypervisor.package pkgs.wireguard-tools ] ++ lib.optional (!here) join;
  };
}
