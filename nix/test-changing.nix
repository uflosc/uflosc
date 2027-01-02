# SPDX-License-Identifier: AGPL-3.0-or-later
# A gateway whose address changes by itself: on its own card, behind a router, and while the management layer can only find it
# by a name. Everything that leads there follows, and how long it was away is written down.
{ self, pkgs }:

let
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
in
{
  name = "uflosc-changing";

  nodes.gate = {
    imports = [ common ];
    environment.systemPackages = [ pkgs.nftables ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
  };
  nodes.box = {
    environment.systemPackages = [ pkgs.curl pkgs.dig ];
    networking.useNetworkd = true;
  };
  nodes.home = {
    imports = [ common ];
    environment.systemPackages = [ pkgs.nftables ];
    uflosc.hypervisor.enable = true;
  };

  testScript = { nodes, ... }: ''
    import json
    import time

    API = "http://127.0.0.1:18110/api/v1"
    # On the internet, as everybody else: with the usual addresses of a test nobody would be reached from outside.
    HOME, BOX = "9.9.9.1", "9.9.9.2"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def where():
        return api("GET", "/cloud")["changing"][0]

    def journal():
        return int(home.succeed("wc -l < /var/lib/uflosc/events.jsonl"))

    def moves(before, after):
        # Another address, and the one from before is gone at once.
        gate.succeed(f"ip address add {after}/24 dev eth1")
        if before:
            gate.succeed(f"ip address del {before}/24 dev eth1")

    def on_card(address):
        # How the gateway talks to the internet. Without this it is the card of the test, with a private address.
        gate.succeed(f"ip route replace 192.0.2.0/24 dev eth1 src {address}")

    def back(address, what, most):
        # Until somebody who only knows the name gets an answer, by what DNS says.
        start = time.monotonic()
        def answers(_):
            at = box.succeed(f"dig +time=1 +tries=1 +short @{HOME} dyn.example.org A || true").strip()
            return at == address and "badauth" in box.succeed(f"curl -sk -m 2 --resolve dyn.example.org:443:{address} https://dyn.example.org/nic/update || true")
        retry(answers, timeout_seconds=most)
        print(f"MEASURED {what}: away for {time.monotonic() - start:.0f} seconds")

    start_all()
    for node, address in [(home, HOME), (box, BOX), (gate, "9.9.9.20")]:
        node.wait_for_unit("multi-user.target")
        node.succeed(f"ip address add {address}/24 dev eth1")
    on_card("9.9.9.20")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    def linked(_):
        return any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"])
    retry(linked, timeout_seconds=60)
    gate.wait_for_unit("uflosc-link.service")

    me = next(host for host in api("GET", "/cloud")["hosts"])
    mine = {"name": me["name"], "system": "linux", "arch": me["arch"], "driver": "hypervisor"}
    api("PUT", f"/hosts/{me['id']}", {**mine, "endpoint": f"{HOME}:51820", "zones": ["example.org"]})
    other = {"name": "gate", "system": "linux", "arch": me["arch"], "driver": "gateway",
        "endpoint": "9.9.9.20:51820", "link_key": gate.succeed("uflosc-host key").strip(), "changing": True}
    host = api("POST", "/hosts", other)["id"]
    gate.succeed(f"echo '{api('POST', '/invites', {'host': host})['invite']}' | uflosc-join")
    api("PUT", "/updates", {"name": "dyn.example.org", "host": host})
    back("9.9.9.20", "the first time", 120)

    with subtest("another address on its own card"):
        retry(lambda _: where()["by"] == "card" and where()["changed_ms"], timeout_seconds=40)
        entries = journal()
        moves("9.9.9.20", "9.9.9.21")
        on_card("9.9.9.21")
        back("9.9.9.21", "its own card", 90)
        assert where()["ipv4"] == "9.9.9.21" and where()["problem"] is None, where()
        assert " 60\tIN\tA" in box.succeed(f"dig +noall +answer @{HOME} dyn.example.org A").replace("\t60\t", " 60\t")
        assert journal() == entries, "where it is now is not in the journal"

    with subtest("behind a router: the other host says where it is"):
        gate.succeed("ip route del 192.0.2.0/24")
        retry(lambda _: where()["by"] == "host", timeout_seconds=60)
        assert where()["ipv4"] == "9.9.9.21" and where()["problem"] is None, where()
        moves("9.9.9.21", "9.9.9.22")
        back("9.9.9.22", "behind a router", 120)
        assert where()["ipv4"] == "9.9.9.22" and journal() == entries

    with subtest("where nobody gets in from outside, that is said"):
        gate.succeed("nft add table inet shut; nft add chain inet shut in '{ type filter hook input priority -300; }'; nft add rule inet shut in iifname eth1 tcp dport 443 drop")
        retry(lambda _: "nobody gets in from outside at 9.9.9.22:443" in (where()["problem"] or ""), timeout_seconds=120)
        gate.succeed("nft delete table inet shut")
        retry(lambda _: where()["problem"] is None, timeout_seconds=120)
        # An address its provider shares: that is known at once, and the name stays where it was.
        gate.succeed("ip address add 100.64.0.5/32 dev eth1; ip route replace 192.0.2.0/24 dev eth1 src 100.64.0.5")
        retry(lambda _: "shares the address 100.64.0.5" in (where()["problem"] or ""), timeout_seconds=40)
        assert where()["ipv4"] == "9.9.9.22"
        gate.succeed("ip route del 192.0.2.0/24; ip address del 100.64.0.5/32 dev eth1")
        retry(lambda _: where()["problem"] is None, timeout_seconds=60)

    with subtest("after a restart of the management layer it is still there"):
        home.succeed("systemctl restart uflosc")
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
        assert where()["ipv4"] == "9.9.9.22", where()
        assert home.succeed("stat -c %a /var/lib/uflosc/addresses.json").strip() == "600"

    with subtest("a management layer nobody reaches finds it again by its name"):
        def named(address):
            home.succeed(f"! test -L /etc/hosts || cp --remove-destination $(readlink -f /etc/hosts) /etc/hosts; sed -i '/gate.example.net/d' /etc/hosts; echo '{address} gate.example.net' >> /etc/hosts")
        named("9.9.9.22")
        # WireGuard looks the name up itself once, when the link takes the order up: the address changes after that.
        since = "systemctl show -P ActiveEnterTimestampMonotonic uflosc-link"
        before = home.succeed(since).strip()
        api("PUT", f"/hosts/{host}", {**other, "endpoint": "gate.example.net:51820"})
        home.wait_until_succeeds(f"systemctl is-active uflosc-link && test $({since}) != {before}", timeout=60)
        api("PUT", f"/hosts/{me['id']}", {**mine, "zones": []})
        # Behind a router: whom it did not talk to first does not get in.
        home.succeed("nft add table inet router; nft add chain inet router in '{ type filter hook input priority -10; }'; nft add rule inet router in iifname eth1 udp dport 51820 ct state new drop; nft add rule inet router in iifname eth1 tcp dport 53 drop")
        home.wait_until_succeeds("wg show uflosc-wg endpoints | grep -q 9.9.9.22:51820", timeout=60)
        home.wait_until_succeeds("ping -c1 -W1 $(wg show uflosc-wg allowed-ips | grep -oE '[0-9.]+/32' | head -1 | cut -d/ -f1)", timeout=60)
        peer = home.succeed("wg show uflosc-wg allowed-ips | grep -oE '[0-9.]+/32' | head -1 | cut -d/ -f1").strip()
        moves("9.9.9.22", "9.9.9.23")
        start = time.monotonic()
        named("9.9.9.23")
        home.wait_until_succeeds("wg show uflosc-wg endpoints | grep -q 9.9.9.23:51820", timeout=120)
        home.wait_until_succeeds(f"ping -c1 -W1 {peer}", timeout=60)
        print(f"MEASURED by a name: away for {time.monotonic() - start:.0f} seconds after the name says the new address")
        retry(lambda _: where()["ipv4"] == "9.9.9.23", timeout_seconds=60)
        home.succeed("journalctl -u uflosc-watch -o cat | grep -q 'gate.example.net:51820 is at 9.9.9.23:51820 now'")

    with subtest("nobody sees more than they should"):
        assert gate.succeed("stat -c '%a %G' /run/uflosc-watch/seen.json").split() == ["640", "uflosc-net"]
        private = [node.succeed("cat /var/lib/uflosc-link/key").strip() for node in [home, gate]]
        for node in [home, gate]:
            for key in private:
                node.fail(f"journalctl -o cat | grep -qF -- '{key}'")
  '';
}
