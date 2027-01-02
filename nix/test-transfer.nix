# SPDX-License-Identifier: AGPL-3.0-or-later
# A name server that is not ours answers for a zone as well: BIND, which shares no code with us. The entry for DNSSEC is
# only shown once it answers with the signatures of the cloud. Then BIND and Knot fetch the zone themselves, with keys.
{ self, pkgs }:

let
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
  named = pkgs.writeText "named.conf" ''
    options {
      directory "/var/named";
      pid-file none;
      session-keyfile "/var/named/session.key";
      listen-on { any; };
      listen-on-v6 { any; };
      recursion no;
      dnssec-validation no;
    };
    controls { };
    zone "example.org" { type primary; file "/var/named/example.org.zone"; };
  '';
  # The zone fetched from the cloud, as their manuals say.
  binds = pkgs.writeText "named.conf" ''
    options {
      directory "/var/named";
      pid-file none;
      session-keyfile "/var/named/session.key";
      listen-on { any; };
      listen-on-v6 { any; };
      recursion no;
      dnssec-validation no;
    };
    controls { };
    key "NAME" { algorithm ALGORITHM; secret "SECRET"; };
    zone "example.org" {
      type secondary; file "/var/named/fetched";
      primaries { GATE key "NAME"; };
      allow-notify { key "NAME"; };
    };
  '';
  knots = pkgs.writeText "knot.conf" ''
    server:
      listen: HOME@53
      rundir: /run/knot
    database:
      storage: /var/lib/knot
    key:
      - id: NAME
        algorithm: ALGORITHM
        secret: SECRET
    remote:
      - id: gate
        address: GATE@53
        key: NAME
    acl:
      - id: gate
        key: NAME
        action: notify
    zone:
      - domain: example.org
        storage: /var/lib/knot
        master: gate
        acl: gate
  '';
  # The zone as somebody would write it who knows nothing of its signatures.
  unsigned = pkgs.writeText "example.org.zone" ''
    $TTL 300
    @ SOA ns.example.org. hostmaster.example.org. 1 3600 600 604800 60
    @ NS ns.example.org.
    @ NS ns.example.net.
    ns A 203.0.113.9
  '';
in
{
  name = "uflosc-transfer";

  nodes.gate = {
    imports = [ common ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
  };
  nodes.other = {
    environment.systemPackages = [ pkgs.bind ];
    networking.useNetworkd = true;
    networking.firewall = { allowedTCPPorts = [ 53 ]; allowedUDPPorts = [ 53 ]; };
  };
  nodes.home = { nodes, ... }: {
    imports = [ common ];
    environment.systemPackages = [ pkgs.dig pkgs.bind pkgs.knot-dns pkgs.unbound ];
    uflosc.hypervisor.enable = true;
    networking.hosts.${nodes.other.networking.primaryIPAddress} = [ "ns.example.net" ];
  };

  testScript = { nodes, ... }: ''
    import json

    HOME = "${nodes.home.networking.primaryIPAddress}"
    API = "http://127.0.0.1:18110/api/v1"
    GATE = "${nodes.gate.networking.primaryIPAddress}"
    OTHER = "${nodes.other.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def zone():
        return api("GET", "/cloud")["zones"][0]

    def says(problem):
        # It is asked again every minute while something is wrong.
        def check(_):
            return [server["problem"] for server in zone()["foreign"]] == [problem]
        retry(check, timeout_seconds=120)

    def answers(file):
        # BIND starts with this file as the zone.
        other.succeed("systemctl stop named-test 2>/dev/null || true", f"mkdir -p /var/named && cp {file} /var/named/example.org.zone")
        other.succeed("systemd-run --unit=named-test --collect named -f -c ${named}")
        home.wait_until_succeeds(f"dig +time=2 +tries=1 +short @{OTHER} example.org SOA | grep hostmaster", timeout=60)

    start_all()
    for node in [gate, other, home]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    def linked(_):
        return any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"])
    retry(linked, timeout_seconds=60)

    with subtest("a zone at one host, as before"):
        gate.wait_for_unit("uflosc-link.service")
        made = api("POST", "/hosts", {"name": "gate", "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "driver": "gateway", "endpoint": f"{GATE}:51820", "link_key": gate.succeed("uflosc-host key").strip(), "zones": ["example.org"]})["id"]
        gate.succeed(f"echo '{api('POST', '/invites', {'host': made})['invite']}' | uflosc-join")
        api("POST", "/records", {"name": "example.org", "data": {"type": "MX", "preference": 10, "server": "mail.example.org"}})
        api("POST", "/records", {"name": "mail.example.org", "data": {"type": "A", "address": "203.0.113.9"}})
        home.wait_until_succeeds(f"dig +short @{GATE} example.org MX | grep -q mail", timeout=90)
        ds = zone()["ds"]
        assert ds and zone()["foreign"] == []

    with subtest("a name server elsewhere is named, but not trusted while nobody is there"):
        api("POST", "/records", {"name": "example.org", "data": {"type": "NS", "server": "ns.example.net"}})
        home.wait_until_succeeds(f"test \"$(dig +short @{GATE} example.org NS | sort | tr '\\n' ' ')\" = 'ns.example.net. ns.example.org. '", timeout=60)
        says("it cannot be reached")
        assert zone()["ds"] is None and zone()["dnskey"] is None

    with subtest("nor while it answers without signatures"):
        answers("${unsigned}")
        says("it answers without signatures")
        assert zone()["ds"] is None

    with subtest("with the finished zone it is, and others believe it"):
        finished = gate.succeed("base64 -w0 /run/uflosc-dns/example.org.zone").strip()
        other.succeed(f"echo {finished} | base64 -d > /root/signed.zone")
        answers("/root/signed.zone")
        says(None)
        assert zone()["ds"] == ds
        tag, algorithm, kind, digest = ds.split()
        home.succeed(f"echo 'trust-anchors {{ example.org. static-ds {tag} {algorithm} {kind} \"{digest}\"; }};' > /root/anchor")
        for kind, data in [("MX", "10 mail.example.org."), ("NS", "ns.example.net.")]:
            home.succeed(f"delv @{OTHER} -a /root/anchor +root=example.org example.org {kind} | tee /dev/stderr | grep -q 'fully validated'")
            home.succeed(f"dig +short @{OTHER} example.org {kind} | grep -F '{data}'")

    with subtest("without it everything is as before"):
        other.succeed("systemctl stop named-test")
        record = next(one["id"] for one in api("GET", "/cloud")["records"] if one["data"]["type"] == "NS")
        api("DELETE", f"/records/{record}")
        assert zone()["ds"] == ds and zone()["foreign"] == []
        home.wait_until_succeeds(f"test \"$(dig +short @{GATE} example.org NS)\" = ns.example.org.", timeout=60)

    def fetches(node, key=None, address=GATE):
        # Whether somebody there gets the whole zone.
        shown = f"-y {key['algorithm']}:{key['name']}:{key['secret']}" if key else ""
        return "mail.example.org" in node.succeed(f"dig +time=3 +tries=1 {shown} @{address} example.org AXFR || true")

    def soon(wanted, node, key=None):
        retry(lambda _: fetches(node, key) == wanted, timeout_seconds=60)

    def filled(file, key):
        fill = {"NAME": key["name"], "ALGORITHM": key["algorithm"], "SECRET": key["secret"].replace("/", "\\/"), "GATE": GATE, "HOME": HOME}
        return f"sed '{';'.join(f's/{name}/{value}/g' for name, value in fill.items())}' {file}"

    def serial(server):
        return home.succeed(f"dig +time=2 +tries=1 +short @{server} example.org SOA").split()[2]

    def same(_):
        return serial(GATE) == serial(OTHER) == serial(HOME)

    def believed(server, name, kind, says):
        # By a resolver that shares no code with the signer, and knows the DS alone.
        home.succeed(f"printf 'server:\n  trust-anchor: \"example.org. DS {ds}\"\nstub-zone:\n  name: example.org\n  stub-addr: {server}\n' > /tmp/unbound.conf")
        home.succeed(f"unbound-host -C /tmp/unbound.conf -v -t {kind} {name} > /tmp/said; grep -F '(secure)' /tmp/said | grep -F '{says}' || {{ cat /tmp/said; false; }}")

    def may(name, body):
        return {"zone": "example.org", "name": name, **body}

    secrets = []
    with subtest("nobody fetches a zone unless they are named"):
        assert not fetches(other) and not fetches(home) and not fetches(gate, address="127.0.0.1")
        assert gate.succeed("stat -c '%a %U %G' /var/lib/uflosc-secrets").split() == ["2750", "uflosc-host", "uflosc-secrets"]

    with subtest("with a key of every kind, and not without it"):
        for algorithm in ["hmac-sha512", "hmac-sha384", "hmac-sha256"]:
            made = api("POST", "/transfers", may("BIND", {"addresses": [OTHER], "notify": [OTHER], "keys": [{"algorithm": algorithm}]}))
            binds = made["secrets"][0]
            secrets.append(binds["secret"])
            soon(True, other, binds)
            # Without it, with another one, or from elsewhere: nothing.
            assert not fetches(other)
            assert not fetches(other, {**binds, "secret": "A" * 42 + "I="})
            assert not fetches(other, {**binds, "name": "other.example.org"})
            assert not fetches(home, binds)
            if algorithm != "hmac-sha256":
                api("DELETE", f"/transfers/{made['transfer']['id']}")
                soon(False, other, binds)
        bind = made["transfer"]["id"]

    with subtest("BIND and Knot fetch it, and others believe what they say"):
        # Knot gets a key somebody else made, and may come from everywhere.
        knot = {"name": "theirs", "algorithm": "hmac-sha256", "secret": home.succeed("head -c 32 /dev/urandom | base64 -w0")}
        secrets.append(knot["secret"])
        made = api("POST", "/transfers", may("Knot", {"notify": [HOME], "keys": [knot]}))
        assert made["secrets"] == []
        soon(True, home, knot)
        other.succeed("rm -rf /var/named && mkdir -p /var/named", filled("${binds}", binds) + " > /root/named.conf")
        other.succeed("systemd-run --unit=binds --collect named -f -c /root/named.conf")
        home.succeed("mkdir -p /run/knot /var/lib/knot", filled("${knots}", knot) + " > /root/knot.conf")
        home.succeed("systemd-run --unit=knots --collect knotd -c /root/knot.conf")
        for server in [OTHER, HOME]:
            home.wait_until_succeeds(f"dig +time=2 +tries=1 +short @{server} example.org MX | grep -q mail", timeout=30)
            believed(server, "example.org", "MX", "mail.example.org")
        retry(same, timeout_seconds=30)

    with subtest("they are told of a change"):
        before = serial(GATE)
        api("POST", "/records", {"name": "new.example.org", "data": {"type": "A", "address": "203.0.113.10"}})
        # Of themselves they would look after an hour.
        for server in [OTHER, HOME]:
            home.wait_until_succeeds(f"dig +time=2 +tries=1 +short @{server} new.example.org A | grep -qF 203.0.113.10", timeout=60)
            believed(server, "new.example.org", "A", "203.0.113.10")
        assert int(serial(GATE)) > int(before)

    with subtest("the key changes, and nothing is missed"):
        both = api("PUT", f"/transfers/{bind}", may("BIND", {"addresses": [OTHER], "notify": [OTHER], "keys": [{"name": binds["name"]}, {}]}))
        new = both["secrets"][0]
        secrets.append(new["secret"])
        soon(True, other, new)
        assert fetches(other, binds)
        other.succeed(filled("${binds}", new) + " > /root/named.conf", "systemctl stop binds")
        other.succeed("systemd-run --unit=binds2 --collect named -f -c /root/named.conf")
        api("PUT", f"/transfers/{bind}", may("BIND", {"addresses": [OTHER], "notify": [OTHER], "keys": [{"name": new["name"]}]}))
        soon(False, other, binds)
        api("POST", "/records", {"name": "newer.example.org", "data": {"type": "A", "address": "203.0.113.11"}})
        for server in [OTHER, HOME]:
            home.wait_until_succeeds(f"dig +time=2 +tries=1 +short @{server} newer.example.org A | grep -qF 203.0.113.11", timeout=60)

    with subtest("the management layer starts anew, and the serial goes on"):
        before = serial(GATE)
        home.succeed("systemctl restart uflosc")
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q newer.example.org", timeout=60)
        api("POST", "/records", {"name": "last.example.org", "data": {"type": "A", "address": "203.0.113.12"}})
        for server in [OTHER, HOME]:
            home.wait_until_succeeds(f"dig +time=2 +tries=1 +short @{server} last.example.org A | grep -qF 203.0.113.12", timeout=90)
        assert int(serial(GATE)) > int(before)

    with subtest("no secret lies open"):
        gate.succeed("test \"$(stat -c '%a %U %G' /var/lib/uflosc-secrets/tsig.conf)\" = '640 uflosc-host uflosc-secrets'")
        for user in ["uflosc-ways", "uflosc-ports", "nobody"]:
            gate.fail(f"runuser -u {user} -- cat /var/lib/uflosc-secrets/tsig.conf")
        said = json.dumps([api("GET", path) for path in ["/cloud", "/history", "/description"]])
        for secret in secrets:
            assert secret not in said
            for node, where in [(gate, "/var/lib/uflosc-networks /var/lib/uflosc-host /run/uflosc-dns"), (home, "/var/lib/uflosc /var/lib/private/uflosc /var/lib/uflosc-networks")]:
                node.fail(f"grep -rqF -- '{secret}' {where} 2>/dev/null")
                node.fail(f"journalctl -o cat _SYSTEMD_UNIT=uflosc.service + _SYSTEMD_UNIT=uflosc-host.service + _SYSTEMD_UNIT=uflosc-dns.service | grep -qF -- '{secret}'")
        # Where it does belong, the search finds it.
        gate.succeed(f"grep -qF -- '{new['secret']}' /var/lib/uflosc-secrets/tsig.conf")

    with subtest("without a key, only from the address that was named"):
        api("PUT", f"/transfers/{bind}", may("BIND", {"addresses": [OTHER]}))
        soon(True, other)
        assert not fetches(home)
        for one in api("GET", "/cloud")["transfers"]:
            api("DELETE", f"/transfers/{one['id']}")
        soon(False, other)
        gate.wait_until_succeeds("test ! -s /var/lib/uflosc-secrets/tsig.conf", timeout=30)
        assert zone()["ds"] == ds
  '';
}
