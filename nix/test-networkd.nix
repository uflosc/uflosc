# SPDX-License-Identifier: AGPL-3.0-or-later
# A rented machine: DHCP gives it an address with /32, and a router outside of that. However often networkd starts anew there –
# every update does that –, it is online again, and what leads machines out through another host stays all the time.
{ self, pkgs }:

let
  lib = pkgs.lib;
  # As the agent writes them. Nobody knows the key of the other host yet: nothing gets out, and the ways are there.
  orders = machines: pkgs.writeText "link" (builtins.toJSON {
    address = "10.201.0.2";
    peers = [ ];
    elsewhere = [ ];
    leaving = { through = null; inherit machines; };
  });
in
{
  name = "uflosc-networkd";

  nodes.router = {
    networking.useDHCP = false;
    networking.firewall.enable = false;
    networking.interfaces.eth1.ipv4.addresses = lib.mkForce [ { address = "192.0.2.1"; prefixLength = 24; } ];
    services.dnsmasq = {
      enable = true;
      settings = {
        port = 0;
        interface = "eth1";
        dhcp-range = "192.0.2.50,192.0.2.60,255.255.255.0,1h";
        dhcp-option-force = [ "1,255.255.255.255" "3,192.0.2.1" ];
      };
    };
  };
  nodes.machine = {
    imports = [ self.nixosModules.hypervisor ];
    # The part of a hypervisor that this is about, without machines.
    uflosc.gateway.enable = true;
    networking = { useNetworkd = true; useDHCP = false; };
    networking.interfaces.eth1 = { ipv4.addresses = lib.mkForce [ ]; ipv6.addresses = lib.mkForce [ ]; };
    systemd.network.networks."10-eth0" = { matchConfig.Name = "eth0"; linkConfig.Unmanaged = true; };
    systemd.network.networks."40-eth1" = lib.mkForce { matchConfig.Name = "eth1"; networkConfig.DHCP = "ipv4"; };
    systemd.network.wait-online = { anyInterface = true; timeout = 30; };
    # Both start more often here than systemd would let them.
    systemd.services.systemd-networkd.startLimitIntervalSec = lib.mkForce 0;
    systemd.services.systemd-networkd-wait-online.startLimitIntervalSec = 0;
  };

  testScript = ''
    router.start()
    router.wait_for_unit("dnsmasq.service")
    machine.start()
    machine.wait_for_unit("uflosc-link.service")

    def ways():
        # Which of two rules for different machines stands first does not matter.
        return machine.succeed("(ip -4 -d rule show priority 5182; ip -4 route show table 51820) | sort")

    def anew():
        machine.succeed("systemctl restart systemd-networkd")
        # Without the time limit of the unit: what counts is that it gets there.
        machine.succeed("systemctl restart systemd-networkd-wait-online", timeout=60)
        said = machine.succeed("networkctl --no-legend --no-pager | grep eth1")
        assert "configured" in said, said
        machine.succeed("ping -c 1 -W 2 192.0.2.1")

    with subtest("networkd starts anew, and the machine is online again"):
        assert "/32" in machine.succeed("ip -4 -o address show dev eth1")
        for _ in range(3):
            anew()

    def take_up(orders):
        machine.succeed(f"install -o uflosc-host -g uflosc-net -m 640 {orders} /var/lib/uflosc-networks/link")
        machine.succeed("systemctl restart uflosc-link")

    with subtest("the ways of machines that leave through another host stay, and are not away for a moment"):
        take_up("${orders [ "10.10.0.2" "10.10.0.3" ]}")
        made = ways()
        for part in ["from 10.10.0.2 ", "from 10.10.0.3 ", "unreachable default", "default dev uflosc-wg", "throw 10.0.0.0/8"]:
            assert part in made, made
        machine.succeed("systemd-run --unit looks ip monitor rule route")
        machine.wait_until_succeeds("systemctl is-active looks")
        for _ in range(3):
            anew()
        assert ways() == made, ways()
        gone = "journalctl -u looks -o cat | grep -E 'Deleted.*(5182|51820)'"
        machine.fail(gone)
        # It would have seen it.
        for what, mark in [("rule {} from 10.10.0.9 lookup 51820 priority 5182", "10.10.0.9"), ("route {} throw 192.88.99.0/24 table 51820", "192.88.99.0/24")]:
            machine.succeed("ip -4 " + what.format("add"), "ip -4 " + what.format("del"))
            machine.wait_until_succeeds(f"{gone} | grep -F '{mark}'", timeout=10)
        machine.succeed("systemctl stop looks")

    with subtest("ways from before, which networkd took away, are made anew, and go when nobody leaves there any more"):
        machine.succeed("ip -4 rule del from 10.10.0.2 priority 5182 && ip -4 rule add from 10.10.0.2 lookup 51820 priority 5182")
        machine.succeed("systemctl restart uflosc-link")
        assert ways() == made, ways()
        anew()
        assert ways() == made, ways()
        take_up("${orders [ ]}")
        assert machine.succeed("ip -4 rule show priority 5182").strip() == ""
  '';
}
