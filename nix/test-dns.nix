# SPDX-License-Identifier: AGPL-3.0-or-later
# Two gateways answer for one zone of DNS, signed: both say the same, one is enough while the other is down, and the zone
# moves from one to the other without anything new to enter for DNSSEC where the domain above is managed.
{ self, pkgs }:

let
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
  gateway = {
    imports = [ common ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
  };
in
{
  name = "uflosc-dns";

  nodes.one = gateway;
  nodes.two = gateway;
  nodes.home = {
    imports = [ common ];
    environment.systemPackages = [ pkgs.dig pkgs.bind ];
    uflosc.hypervisor.enable = true;
  };

  testScript = { nodes, ... }: ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    ONE = "${nodes.one.networking.primaryIPAddress}"
    TWO = "${nodes.two.networking.primaryIPAddress}"
    SIX = {ONE: "${nodes.one.networking.primaryIPv6Address}", TWO: "${nodes.two.networking.primaryIPv6Address}"}

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def wish(name, node, address, zones):
        key = node.succeed("uflosc-host key").strip()
        return {"name": name, "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "driver": "gateway", "endpoint": f"{address}:51820", "ipv6": SIX[address], "link_key": key, "zones": zones}

    def join(name, node, address, zones):
        node.wait_for_unit("uflosc-link.service")
        made = api("POST", "/hosts", wish(name, node, address, zones))["id"]
        invite = api("POST", "/invites", {"host": made})["invite"]
        node.succeed(f"echo '{invite}' | uflosc-join")
        node.wait_for_unit("uflosc-host.service")
        return made

    def zone():
        return api("GET", "/cloud")["zones"][0]

    def signed(count):
        def check(_):
            servers = zone()["servers"]
            return len(servers) == count and all(server["signed"] for server in servers)
        retry(check, timeout_seconds=90)

    def trusted(server, name, kind, says, seconds=30):
        # As somebody who has nothing but the DS of the domain above.
        home.wait_until_succeeds(f"delv @{server} -a /root/anchor +root=example.org {name} {kind} > /tmp/said 2>&1; grep -q 'fully validated' /tmp/said && grep -qF '{says}' /tmp/said", timeout=seconds)

    start_all()
    for node in [one, two, home]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    # Only when the cloud knows the link of its own host does an invite say how to get there.
    def linked(_):
        return any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"])
    retry(linked, timeout_seconds=60)

    with subtest("one host answers, and what it says is signed"):
        first = join("one", one, ONE, ["example.org"])
        for name, data in [
            ("example.org", {"type": "MX", "preference": 10, "server": "mail.example.org"}),
            ("example.org", {"type": "CAA", "tag": "issue", "value": "letsencrypt.org"}),
            ("mail.example.org", {"type": "A", "address": "203.0.113.9"}),
            ("_25._tcp.mail.example.org", {"type": "TLSA", "usage": 3, "selector": 1, "matching": 1, "digest": "0A f9 " * 16}),
            ("s1._domainkey.example.org", {"type": "TXT", "text": "k" * 600}),
        ]:
            api("POST", "/records", {"name": name, "data": data})
        signed(1)
        ds = zone()["ds"]
        tag, algorithm, kind, digest = ds.split()
        home.succeed(f"echo 'trust-anchors {{ example.org. static-ds {tag} {algorithm} {kind} \"{digest}\"; }};' > /root/anchor")
        trusted(ONE, "example.org", "MX", "10 mail.example.org.")
        trusted(ONE, "example.org", "CAA", "letsencrypt.org")
        trusted(ONE, "_25._tcp.mail.example.org", "TLSA", "3 1 1 0AF90AF9")
        trusted(ONE, "s1._domainkey.example.org", "TXT", "kkkk")
        trusted(ONE, "nothing.example.org", "A", "ncache nxdomain")
        # With another key above, nobody believes it.
        home.succeed("sed 's/\"[0-9A-F]\\{8\\}/\"00000000/' /root/anchor > /root/wrong")
        home.fail(f"delv @{ONE} -a /root/wrong +root=example.org example.org MX | grep -q 'fully validated'")

    with subtest("a second one says the same"):
        second = join("two", two, TWO, ["example.org"])
        signed(2)
        for server in [ONE, TWO, SIX[ONE], SIX[TWO]]:
            trusted(server, "example.org", "NS", "ns2.example.org.", 60)
            trusted(server, "ns2.example.org", "A", TWO)
            trusted(server, "ns2.example.org", "AAAA", SIX[TWO])
        def same(_):
            whole = [home.succeed(f"for kind in SOA NS MX DNSKEY; do dig +short +dnssec @{server} example.org $kind | sort; done") for server in [ONE, TWO]]
            return whole[0] == whole[1]
        retry(same, timeout_seconds=60)
        assert zone()["ds"] == ds

    with subtest("while one is down, the other one answers"):
        one.shutdown()
        trusted(TWO, "example.org", "MX", "10 mail.example.org.")
        one.start()
        one.wait_for_unit("multi-user.target")
        for server in [ONE, SIX[ONE]]:
            trusted(server, "example.org", "MX", "10 mail.example.org.", 60)

    with subtest("the zone moves, with what is in it and with its key"):
        api("PUT", f"/hosts/{first}", wish("one", one, ONE, []))
        home.wait_until_fails(f"dig +time=2 +tries=1 @{ONE} example.org MX | grep -q mail", timeout=60)
        home.wait_until_succeeds(f"test \"$(dig +short @{TWO} example.org NS)\" = ns2.example.org.", timeout=60)
        trusted(TWO, "example.org", "MX", "10 mail.example.org.")
        assert zone()["ds"] == ds and [server["name"] for server in zone()["servers"]] == ["ns2.example.org"]
        home.fail(f"curl -sS --fail -X DELETE -H 'kernoid-csrf: 1' {API}/hosts/{second}")

    with subtest("it goes on without the management layer"):
        home.succeed("systemctl stop uflosc")
        two.shutdown()
        two.start()
        trusted(TWO, "example.org", "MX", "10 mail.example.org.", 90)
        # Started again, the zone is signed anew and stays what it is.
        home.succeed("systemctl start uflosc")
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q ns2.example.org", timeout=60)
        signed(1)
        trusted(TWO, "example.org", "MX", "10 mail.example.org.")
        assert zone()["ds"] == ds
  '';
}
