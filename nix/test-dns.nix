# SPDX-License-Identifier: AGPL-3.0-or-later
# Two gateways answer for one zone of DNS, signed: both say the same, one is enough while the other is down, and the zone
# moves from one to the other without anything new to enter for DNSSEC where the domain above is managed. The name servers
# get names of their own, also two for one host. The management layer looks how the zone is entered above, where its web
# addresses lead, and which certificates they have.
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
    environment.systemPackages = [ pkgs.ldns.examples ];
  };
  # The domain above, which already names other name servers than the zone, with their addresses beside them; and a resolver
  # that knows nothing but that domain and the DS, and remembers what it was told.
  above = pkgs.writeText "org.zone" ''
    $TTL 300
    org. SOA a.org. hostmaster.org. 1 3600 600 604800 60
    org. NS a.org.
    a.org. A 127.0.0.2
    www.org. A 203.0.113.99
    example.org. NS ns1.example.org.
    example.org. NS dns1.example.org.
    ns1.example.org. A ADDRESS
    dns1.example.org. A ADDRESS
  '';
  registry = pkgs.writeText "nsd.conf" ''
    server:
      username: ""
      chroot: ""
      zonesdir: "/root"
      pidfile: ""
      xfrdfile: ""
      zonelistfile: "/root/zones.list"
      ip-address: 127.0.0.1@5300
      ip-address: 127.0.0.2@53
    remote-control:
      control-enable: no
    zone:
      name: "org"
      zonefile: "/root/org.zone"
  '';
  resolver = pkgs.writeText "unbound.conf" ''
    server:
      username: ""
      chroot: ""
      directory: "/root"
      pidfile: ""
      interface: 127.0.0.1@5301
      interface: 127.0.0.3@53
      do-not-query-localhost: no
      do-ip6: no
      trust-anchor: "example.org. DS TRUST"
    stub-zone:
      name: "org"
      stub-addr: 127.0.0.1@5300
  '';
in
{
  name = "uflosc-dns";

  nodes.one = gateway;
  nodes.two = gateway;
  nodes.home = {
    imports = [ common ];
    environment.systemPackages = [ pkgs.dig pkgs.bind pkgs.nsd pkgs.unbound ];
    uflosc.hypervisor.enable = true;
    # Nobody answers there until the test starts the resolver.
    services.resolved.enable = false;
    networking.resolvconf.enable = false;
    environment.etc."resolv.conf".text = "nameserver 127.0.0.3\n";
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

    def wish(name, node, address, zones, names=None):
        key = node.succeed("uflosc-host key").strip()
        called = {"name_servers": {zone: names for zone in zones}} if names is not None else {}
        return {**called, "name": name, "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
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

    def whole(node, address):
        # What two others say of it, who share no code with us: every name and signature, and a resolver that checks.
        node.succeed("ldns-verify-zone /run/uflosc-dns/example.org.zone")
        home.succeed(f"printf 'server:\n  trust-anchor: \"example.org. DS {ds}\"\nstub-zone:\n  name: example.org\n  stub-addr: {address}\n' > /tmp/unbound.conf")
        home.succeed("unbound-host -C /tmp/unbound.conf -v -t NS example.org | tee /dev/stderr | grep -F '(secure)'")

    def named(address, names):
        says = "".join(f"{name}.example.org.\n" for name in sorted(names))
        home.wait_until_succeeds(f"test \"$(dig +short @{address} example.org NS | sort)\" = \"$(printf '{says}')\"", timeout=60)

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

    with subtest("the name servers get names of their own, two for one host"):
        whole(one, ONE)
        api("PUT", f"/hosts/{first}", wish("one", one, ONE, ["example.org"], ["ns1", "dns.example.org"]))
        for server in [ONE, TWO]:
            named(server, ["ns1", "dns", "ns2"])
            home.succeed(f"dig +short @{server} example.org SOA | grep '^ns1.example.org. '")
            for name in ["ns1.example.org", "dns.example.org"]:
                trusted(server, name, "A", ONE)
                trusted(server, name, "AAAA", SIX[ONE])
            trusted(server, "ns.example.org", "A", "ncache nxdomain")
        retry(same, timeout_seconds=60)
        whole(one, ONE)
        whole(two, TWO)
        assert zone()["ds"] == ds
        # Nothing else gets these names, and who does not speak of them does not change them.
        home.fail(f"curl -sS --fail -X POST -H 'kernoid-csrf: 1' -H 'content-type: application/json' -d '{json.dumps({'name': 'dns.example.org', 'data': {'type': 'A', 'address': '203.0.113.9'}})}' {API}/records")
        api("PUT", f"/hosts/{first}", wish("one", one, ONE, ["example.org"]))
        assert [server["name"] for server in zone()["servers"]] == ["ns1.example.org", "dns.example.org", "ns2.example.org"]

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

    def entered(wanted):
        # The management layer asks the domain above; within ten seconds it says what it knows already.
        def check(_):
            said = api("POST", "/zones/example.org/check")["delegation"]
            return all(said[what] == value for what, value in wanted.items())
        retry(check, timeout_seconds=60)
        return zone()["delegation"]

    def above(*lines):
        # Enters these as well where the domain above is managed.
        home.succeed("systemctl stop registry 2>/dev/null || true", "sed 's/ADDRESS/" + TWO + "/' ${above} > /root/org.zone")
        for line in lines:
            home.succeed(f"echo '{line}' >> /root/org.zone")
        home.succeed("systemd-run --unit=registry --collect nsd -d -c ${registry}")
        home.wait_until_succeeds("dig +short -p 5300 @127.0.0.1 org SOA | grep a.org", timeout=30)

    def resolved(name, kind, says):
        home.succeed(f"dig -p 5301 @127.0.0.1 {name} {kind} > /tmp/said; grep -qF '{says}' /tmp/said && grep -q 'flags:.* ad' /tmp/said || {{ cat /tmp/said; false; }}")

    with subtest("the domain above names two others already, which the zone does not know yet"):
        said = zone()["delegation"]
        assert (said["state"], said["found"], said["ds"]) == ("unknown", [], None) and said["checked_ms"], said
        above()
        home.succeed(f"sed 's/TRUST/{ds}/' ${resolver} > /root/resolver.conf")
        home.succeed("systemd-run --unit=resolver unbound -d -c /root/resolver.conf")
        home.wait_until_succeeds("dig +time=2 +tries=1 -p 5301 @127.0.0.1 example.org MX | grep -q mail", timeout=30)
        named(TWO, ["ns2"])
        resolved("example.org", "MX", "mail.example.org.")
        resolved("example.org", "NS", "ns2.example.org.")
        said = entered({"state": "other", "ds": "none", "found": ["dns1.example.org", "ns1.example.org"]})
        assert said["problem"] == "ns2.example.org is not entered above", said

    with subtest("one host is both name servers a registrar asks for"):
        api("PUT", f"/hosts/{second}", wish("two", two, TWO, ["example.org"], ["ns1", "dns1"]))
        named(TWO, ["ns1", "dns1"])
        # It still remembers the name server that is gone, and finds what it did not ask for before; so does one that starts anew.
        resolved("mail.example.org", "A", "203.0.113.9")
        home.succeed("systemctl stop resolver", "systemd-run --unit=resolver2 unbound -d -c /root/resolver.conf")
        home.wait_until_succeeds("dig +time=2 +tries=1 -p 5301 @127.0.0.1 example.org MX | grep -q mail", timeout=30)
        resolved("example.org", "NS", "dns1.example.org.")
        resolved("ns1.example.org", "A", TWO)
        for name in ["ns1.example.org", "dns1.example.org"]:
            trusted(TWO, name, "A", TWO)
            trusted(SIX[TWO], name, "AAAA", SIX[TWO])
        whole(two, TWO)
        assert zone()["ds"] == ds

    with subtest("the management layer sees what is entered above"):
        entered({"state": "right", "ds": "none", "problem": None})
        above(f"example.org. DS {ds}")
        entered({"state": "right", "ds": "right", "problem": None})
        above(f"example.org. DS {tag} {algorithm} {kind} {'0' * 64}")
        said = entered({"state": "right", "ds": "wrong"})
        assert "another key" in said["problem"], said
        # Asked at the name server of the domain above itself: what the resolver remembers does not count.
        above("example.org. NS ns.example.net.")
        said = entered({"state": "other", "ds": "none"})
        assert said["problem"] == "ns.example.net is entered above, and is none of its name servers", said
        above()

    with subtest("and where web addresses lead, with which certificate"):
        network = api("POST", "/networks", {"name": "inside"})["id"]
        names = ["www.example.org", "www.org", "gone.org"]
        api("POST", "/vms", {"name": "web", "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}", "cpus": 1, "memory_mib": 512,
            "disk_gib": 3, "networks": [network], "ways": [{"name": name, "port": 80, "host": second} for name in names]})
        home.wait_until_succeeds(f"dig +short @{TWO} www.example.org A | grep -qF {TWO}", timeout=60)
        def leads(name, state, found):
            def check(_):
                said = api("POST", f"/ways/{name}/check")["dns"]
                return said["state"] == state and sorted(said["found"]) == sorted(found)
            retry(check, timeout_seconds=90)
        leads("www.example.org", "here", [TWO, SIX[TWO]])
        leads("www.org", "elsewhere", ["203.0.113.99"])
        leads("gone.org", "missing", [])
        def certified(_):
            ways = {way["name"]: way["certificate"] for way in api("GET", "/cloud")["ways"]}
            return all(ways[name] and "Caddy" in ways[name]["issuer"] for name in names)
        retry(certified, timeout_seconds=120)
        shown = next(way["certificate"] for way in api("GET", "/cloud")["ways"] if way["name"] == "www.example.org")
        now = int(home.succeed("date +%s")) * 1000
        assert shown["not_before_ms"] <= now < shown["not_after_ms"], shown

    with subtest("names are sent on to a web address elsewhere, also the zone itself, and to no other"):
        def visit(name, path="/", scheme="https", address=TWO):
            at = f"[{address}]" if ":" in address else address
            return home.succeed(f"curl -sk -m 5 --path-as-is -o /dev/null -w '%{{http_code}} %{{redirect_url}}' --resolve {name}:443:{at} --resolve {name}:80:{at} '{scheme}://{name}{path}'")
        def redirect(names, target, **more):
            return {"names": names, "target": target, "host": second, **more}
        made = api("POST", "/redirects", redirect(["example.org", "old.example.org"], "https://www.example.net"))["id"]
        for name in ["example.org", "old.example.org"]:
            trusted(TWO, name, "A", TWO, 60)
            trusted(TWO, name, "AAAA", SIX[TWO])
        # What else the zone says of itself stays.
        trusted(TWO, "example.org", "MX", "10 mail.example.org.")
        home.wait_until_succeeds(f"curl -sk -m 5 --fail -o /dev/null --resolve old.example.org:443:{TWO} https://old.example.org/", timeout=90)
        for name in ["example.org", "old.example.org"]:
            for address in [TWO, SIX[TWO]]:
                said = visit(name, "/help?a=b&c", address=address)
                assert said == "302 https://www.example.net/help?a=b&c", said
        said = visit("example.org", "/help", "http")
        assert said == "308 https://example.org/help", said
        for path in ["//evil.example/", "/@evil.example", "/%7Benv.HOME%7D"]:
            said = visit("example.org", path)
            assert said.startswith("302 https://www.example.net/") and "/var/lib" not in said, said
        def has_certificates(_):
            web = api("GET", "/cloud")["redirects"][0]["web"]
            return len(web) == 2 and all(name["certificate"] and "Caddy" in name["certificate"]["issuer"] for name in web)
        retry(has_certificates, timeout_seconds=120)
        def refused(method, path, body):
            home.fail(f"curl -sS --fail -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' -d '{json.dumps(body)}' {API}{path}")
        refused("POST", "/redirects", redirect(["www.example.org"], "https://www.example.net"))
        refused("POST", "/redirects", redirect(["new.example.org"], "https://new.example.org/there"))
        refused("POST", "/records", {"name": "old.example.org", "data": {"type": "A", "address": "203.0.113.9"}})
        # Changed, it says so at once; taken out, nobody finds the names there any more.
        api("PUT", f"/redirects/{made}", redirect(["old.example.org"], "https://www.example.net/new?from=old", path=False, permanent=True))
        home.wait_until_succeeds(f"curl -sk -m 5 -o /dev/null -w '%{{http_code}} %{{redirect_url}}' --resolve old.example.org:443:{TWO} 'https://old.example.org/help?a' | grep -qxF '301 https://www.example.net/new?from=old'", timeout=60)
        trusted(TWO, "example.org", "A", "ncache nxrrset", 60)
        api("DELETE", f"/redirects/{made}")
        trusted(TWO, "old.example.org", "A", "ncache nxdomain", 60)
        # Left for what follows, when the management layer is gone.
        api("POST", "/redirects", redirect(["old.example.org"], "https://www.example.net"))
        trusted(TWO, "old.example.org", "A", TWO, 60)

    with subtest("it goes on without the management layer"):
        home.succeed("systemctl stop uflosc")
        two.shutdown()
        two.start()
        trusted(TWO, "example.org", "MX", "10 mail.example.org.", 90)
        two.wait_for_unit("uflosc-ways.service")
        home.wait_until_succeeds(f"curl -sk -m 5 -o /dev/null -w '%{{redirect_url}}' --resolve old.example.org:443:{TWO} https://old.example.org/a | grep -qxF https://www.example.net/a", timeout=60)
        # Started again, the zone is signed anew and stays what it is.
        home.succeed("systemctl start uflosc")
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q dns1.example.org", timeout=60)
        signed(2)
        trusted(TWO, "example.org", "MX", "10 mail.example.org.")
        named(TWO, ["ns1", "dns1"])
        assert zone()["ds"] == ds
  '';
}
