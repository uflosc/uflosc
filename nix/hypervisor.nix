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
  # Only hosts come here, through the link between them: what devices elsewhere report about their address.
  devices = "${lib.head (lib.splitString "/" cfg.address)}:18112";
  elsewhere = cfg.managementLayer && cfg.agentsUrl != null;
  login = cfg.login;
  # Over plain HTTP kernoid-auth logs in only when told that this is meant; here that is the way over 127.0.0.1.
  settings = lib.optionalAttrs elsewhere { agents_url = cfg.agentsUrl; } // lib.optionalAttrs (login != null) {
    client_secret_file = "/run/credentials/uflosc.service/client-secret";
    login = {
      inherit (login) issuer;
      client_id = login.clientId;
      redirect_uri = "${login.url}/auth/callback";
      allow_private = login.allowPrivate || lib.hasPrefix "http://" login.url;
    };
  } // lib.optionalAttrs (login != null && login.cliClientId != null) {
    cli_client_id = login.cliClientId;
  } // lib.optionalAttrs (login != null && login.afterLogout != null) {
    after_logout = login.afterLogout;
  };
  # What the management layer takes as a recipe (`recipe` in crates/uflosc-core), as the name of a folder: without a `/`.
  isRecipe = name: lib.stringLength name <= 200 && builtins.match "[A-Za-z0-9_@:-]+(\\.[A-Za-z0-9_@:-]+){2,}" name != null;
  images = pkgs.linkFarm "uflosc-images" cfg.images;
  # For RISC-V nobody has built QEMU yet, so there it is built without what draws windows and plays sound: a third of all.
  qemu =
    if pkgs.stdenv.hostPlatform.isRiscV then
      (pkgs.qemu_kvm.override { minimal = true; enableBlobs = true; enableTools = true; seccompSupport = true; })
      # The small one of nixpkgs has the library for device trees only for the machine that builds it.
      .overrideAttrs (old: { buildInputs = old.buildInputs ++ [ pkgs.dtc ]; })
    else
      pkgs.qemu_kvm;
  host = lib.getExe' cfg.package "uflosc-host";
  environment = config.uflosc.link.environment // {
    UFLOSC_IMAGES = "${images}";
    UFLOSC_MACHINES = machines;
    UFLOSC_FIRMWARE = "${qemu}/share/qemu";
  };
  inherit (config.uflosc.link) separate;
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
    agentsUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "http://192.168.1.10:18111";
      description = ''
        Where agents in machines elsewhere, such as in omaflake, reach the management layer here. Opens port 18111 for them,
        on every card; the designer is not served there. What is said is signed, but not encrypted.
      '';
    };
    managementLayer = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Whether the management layer runs here too. The designer then answers on 127.0.0.1:18110 – without `login`, whoever
        has an account on this machine is the admin. Without the management layer, `uflosc-host join` takes an invite.
      '';
    };
    login = lib.mkOption {
      default = null;
      description = "The login with kernoid, or another OpenID provider, for the management layer here (docs/server.md).";
      type = lib.types.nullOr (lib.types.submodule {
        options = {
          issuer = lib.mkOption {
            type = lib.types.str;
            example = "https://id.example.org";
            description = "The provider.";
          };
          clientId = lib.mkOption {
            type = lib.types.str;
            description = "The id of uflosc's application there.";
          };
          clientSecretFile = lib.mkOption {
            type = lib.types.str;
            example = "/var/lib/secrets/uflosc-client-secret";
            description = "The file on this machine with the application's secret. Root alone has to be able to read it.";
          };
          cliClientId = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            description = "The id of the public application for `uflosc login`. Without it nobody signs in at a command line.";
          };
          afterLogout = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            example = "https://cloud.example.org/";
            description = "Where the provider sends people after a logout. Only an address that is registered there: otherwise the logout fails.";
          };
          url = lib.mkOption {
            type = lib.types.strMatching "https://[^/]+|http://(127\\.0\\.0\\.1|localhost)(:[0-9]+)?";
            default = "http://127.0.0.1:18110";
            example = "https://cloud.example.org";
            description = ''
              Where the browser finds the designer: through SSH, as the default says, or at a proxy with TLS on this machine.
              The application's redirect address is this and `/auth/callback`.
            '';
          };
          allowPrivate = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "Whether the provider may be at a private address and without TLS, for one in a network of your own.";
          };
        };
      });
    };
    images = lib.mkOption {
      type = lib.types.attrsOf lib.types.path;
      default = { };
      description = "The images machines can be made from, by name: at least three parts with dots between, such as `uflosc.nixos.minimal`.";
    };
    address = lib.mkOption {
      type = lib.types.str;
      default = "10.200.0.1/24";
      description = "The address of this machine for virtual machines that are in no network of the plan; they get theirs from it.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = login == null || cfg.managementLayer;
        message = "uflosc.hypervisor.login is for the management layer, which does not run here.";
      }
      {
        assertion = login == null || !lib.hasPrefix builtins.storeDir login.clientSecretFile;
        message = "uflosc.hypervisor.login.clientSecretFile: everybody can read what is in the Nix store.";
      }
    ] ++ map (name: {
      assertion = isRecipe name;
      message = "uflosc.hypervisor.images.\"${name}\": no machine could be made from it. A name has at least three parts, such as uflosc.nixos.minimal, of letters, digits, - and _.";
    }) (lib.attrNames cfg.images);

    # The module of KVM for its processor the system finds itself, except on RISC-V.
    boot.kernelModules = [ "tun" ] ++ lib.optional pkgs.stdenv.hostPlatform.isRiscV "kvm";
    # In a closed network this host is the only way; it must not tell machines of a shorter one.
    boot.kernel.sysctl."net.ipv4.conf.all.send_redirects" = lib.mkOverride 98 false;

    users.groups = lib.genAttrs [ "uflosc" ] (_: { });
    users.users =
      let
        user = group: { isSystemUser = true; inherit group; };
      in
      {
        uflosc = user "uflosc";
        uflosc-net = user "uflosc-net";
        uflosc-vm = user "uflosc-machines" // { extraGroups = [ "kvm" ]; };
      };

    # The group may do what the owner may, in everything made below.
    systemd.tmpfiles.settings.uflosc.${machines}.d = {
      user = "uflosc-host";
      group = "uflosc-machines";
      mode = "2770";
    };

    # All machines are behind this one (NAT). This bridge is for those without a network, each for itself; the others have
    # the bridges uflosc-net@ makes. Between hosts: link.nix.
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
    networking.firewall.allowedTCPPorts = lib.mkIf elsewhere [ 18111 ];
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
        LoadCredential = lib.mkIf (login != null) "client-secret:${login.clientSecretFile}";
        ExecStart = lib.concatStringsSep " " ([
          "${lib.getExe cfg.package} serve --data /var/lib/uflosc --agents ${agents} --updates ${devices}"
          "--home ${config.networking.hostName} --invite /var/lib/uflosc/invite"
        ] ++ lib.optional (settings != { }) "--config ${pkgs.writers.writeTOML "uflosc.toml" settings}");
        # The agent on this host starts after this, and not without the file. As root: until the program has become its user,
        # nobody else may ask whether it still runs.
        ExecStartPost = "+" + pkgs.writeShellScript "uflosc-invite" ''
          until [ -e /var/lib/uflosc/invite ]; do
            kill -0 "$MAINPID" || exit 1
            sleep 0.1
          done
        '';
        # Until the network of the machines has its address.
        Restart = "always";
        RestartSec = 2;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
      };
    };

    systemd.services.uflosc-host = {
      description = "uflosc, the agent on this host";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "uflosc.service" "uflosc-link.service" "uflosc-guard.service" "polkit.service" ];
      # The order counts only for what is started together, and an update starts one by one.
      wants = lib.mkIf cfg.managementLayer [ "uflosc.service" ];
      # The management layer may take a while to answer.
      startLimitIntervalSec = 0;
      unitConfig.ConditionPathExists = lib.mkIf (!cfg.managementLayer) "/var/lib/uflosc-host/host.json";
      path = [ pkgs.iproute2 qemu config.systemd.package ];
      inherit environment;
      serviceConfig = hardened // {
        User = "uflosc-host";
        Group = "uflosc-machines";
        StateDirectory = "uflosc-host";
        StateDirectoryMode = "0700";
        # The agent notes here when the management layer answered, for uflosc-healthy (update.nix).
        RuntimeDirectory = "uflosc-host";
        ReadWritePaths = [ machines networks "/var/lib/uflosc-secrets" ];
        LoadCredential = lib.mkIf cfg.managementLayer "invite:/var/lib/uflosc/invite";
        ExecStartPre = lib.mkIf cfg.managementLayer "${host} --state /var/lib/uflosc-host join --here %d/invite";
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
      path = [ pkgs.dnsmasq pkgs.iproute2 pkgs.nftables ];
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

    # On the bridges, a machine sends with its own addresses only; a card this was not told about gets nothing through. And
    # from one network into another goes what the rules of the plan allow, also before the management layer is there. It is
    # reloaded, not restarted, so that nothing passes in between, and takes its rules along when a system without it comes.
    systemd.services.uflosc-guard = {
      description = "The firewall between the virtual machines of uflosc";
      wantedBy = [ "multi-user.target" ];
      reloadIfChanged = true;
      path = [ pkgs.iproute2 pkgs.nftables ];
      inherit environment;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStartPre = separate;
        ExecStart = "${host} vm guard";
        ExecReload = [ separate "${host} vm guard" ];
        ExecStop = "-${lib.getExe pkgs.nftables} delete table bridge uflosc";
        CapabilityBoundingSet = [ "CAP_NET_ADMIN" "CAP_DAC_READ_SEARCH" ];
        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [ "AF_NETLINK" "AF_UNIX" ];
      };
    };

    # A machine. It goes on when the agent or the system is replaced, and is shut down with the host.
    systemd.services."uflosc-vm@" = {
      description = "Virtual machine %i of uflosc";
      after = [ "network.target" "uflosc-guard.service" ];
      restartIfChanged = false;
      path = [ pkgs.iproute2 pkgs.nftables qemu ];
      inherit environment;
      serviceConfig = hardened // {
        Type = "exec";
        User = "uflosc-vm";
        Group = "uflosc-machines";
        Slice = "uflosc-machines.slice";
        RuntimeDirectory = "uflosc-vm/%i";
        RuntimeDirectoryMode = "0750";
        # The agent is in this group, and gets to the console alone (`vm wait`): the socket of QEMU can do anything.
        UMask = "0077";
        TemporaryFileSystem = "/var/lib:ro";
        BindPaths = "${machines}/%i";
        # Which networks are closed, for `vm plug`. QEMU itself may not read it.
        BindReadOnlyPaths = networks;
        ExecStartPre = [ separate "+${host} vm plug %i uflosc-vm" ];
        ExecStart = "${host} vm run --run /run/uflosc-vm/%i %i";
        ExecStartPost = "${host} vm wait --run /run/uflosc-vm/%i";
        ExecStop = "${host} vm off --run /run/uflosc-vm/%i";
        ExecStopPost = [ "+${host} vm unplug %i" "-+${host} vm reason %i" ];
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
        if (action.id == "org.freedesktop.systemd1.manage-units" && subject.user == "uflosc-host"
            && action.lookup("unit") == "uflosc-guard.service" && action.lookup("verb") == "reload-or-restart") {
          return polkit.Result.YES;
        }
      });
    '';

    environment.systemPackages = [ cfg.package ];
  };
}
