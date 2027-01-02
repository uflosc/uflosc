# SPDX-License-Identifier: AGPL-3.0-or-later
# Zones that are managed elsewhere: a host fetches them from BIND and from Knot, which share no code with us, and answers
# for them as they are, signatures included. Nobody else can feed it, and it goes on without them for as long as they said.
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
    include "/var/named/keys.conf";
    zone "example.net" {
      type primary; file "/var/named/example.net.zone";
      dnssec-policy default; inline-signing yes;
      allow-transfer { ALLOWED };
      notify explicit; also-notify { GATE key "TOLD"; };
    };
  '';
  # Without NOTIFY, nothing new would be seen for an hour.
  zone = pkgs.writeText "example.net.zone" ''
    $TTL 300
    @ SOA ns.example.net. hostmaster.example.net. 1 3600 600 604800 60
    @ NS ns.example.net.
    @ MX 10 mail.example.net.
    ns A 203.0.113.9
    mail A 203.0.113.9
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
        address: GATE
        key: NAME
        action: transfer
    zone:
      - domain: example.com
        storage: /var/lib/knot
        file: example.com.zone
        dnssec-signing: on
        notify: gate
        acl: gate
  '';
  other = pkgs.writeText "example.com.zone" ''
    $TTL 300
    @ SOA ns.example.com. hostmaster.example.com. 1 3600 600 604800 60
    @ NS ns.example.com.
    ns A 203.0.113.10
    www A 203.0.113.10
  '';
in
{
  name = "uflosc-copies";

  nodes.gate = {
    imports = [ common ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
  };
  nodes.other = {
    environment.systemPackages = [ pkgs.bind pkgs.dig ];
    networking.useNetworkd = true;
    networking.firewall = { allowedTCPPorts = [ 53 ]; allowedUDPPorts = [ 53 ]; };
  };
  nodes.home = {
    imports = [ common ];
    environment.systemPackages = [ pkgs.dig pkgs.bind pkgs.knot-dns pkgs.unbound ];
    uflosc.hypervisor.enable = true;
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

    def refused(path, body):
        said = home.succeed(f"curl -sS -w '\n%{{http_code}}' -X POST -H 'kernoid-csrf: 1' -H 'content-type: application/json' -d '{json.dumps(body)}' '{API}{path}'")
        text, status = said.rsplit("\n", 1)
        assert status == "422", said
        return json.loads(text)

    def copied(zone="example.net"):
        return next(one for one in api("GET", "/cloud")["copies"] if one["zone"] == zone)["hosts"][0]

    def says(part, zone="example.net"):
        def check(_):
            problem = copied(zone)["problem"]
            return problem is None if part is None else part in (problem or "")
        try:
            retry(check, timeout_seconds=150)
        except Exception:
            print(copied(zone), gate.execute("journalctl -u uflosc-dns -o cat | tail -n 30")[1])
            raise

    def ask(name, kind, server=GATE, more=""):
        return home.succeed(f"dig +time=2 +tries=1 +short {more} @{server} {name} {kind} || true").strip()

    def arrives(name, kind, part, seconds=60):
        retry(lambda _: part in ask(name, kind), timeout_seconds=seconds)

    def believed(zone, name, kind, says, ds):
        # By a resolver that shares no code with any of them, and knows the DS alone.
        home.succeed(f"printf 'server:\n  trust-anchor: \"{zone}. DS {ds}\"\nstub-zone:\n  name: {zone}\n  stub-addr: {GATE}\n' > /tmp/unbound.conf")
        home.succeed(f"unbound-host -C /tmp/unbound.conf -v -t {kind} {name} > /tmp/said; grep -F '(secure)' /tmp/said | grep -F '{says}' || {{ cat /tmp/said; false; }}")

    def anchor(server, zone):
        home.wait_until_succeeds(f"dig +time=2 +tries=1 +short @{server} {zone} SOA +dnssec | grep -q SOA", timeout=60)
        return home.succeed(f"dig @{server} {zone} DNSKEY | dnssec-dsfromkey -2 -f - {zone}").strip().splitlines()[0].split(" DS ")[1]

    def bind(keys, allowed, told):
        # BIND as somebody elsewhere has it: who may fetch the zone, and with which key it tells of changes.
        text = "".join(f"key \"{key['name']}\" {{ algorithm {key['algorithm']}; secret \"{key['secret']}\"; }};\n" for key in keys)
        other.succeed(f"mkdir -p /var/named && printf '%s' '{text}' > /var/named/keys.conf")
        named = " ".join(f"key \"{name}\";" for name in allowed)
        other.succeed(f"sed 's/ALLOWED/{named}/; s/GATE/{GATE}/; s/TOLD/{told}/' ${named} > /var/named/named.conf")
        other.succeed("test -e /var/named/example.net.zone || install -m 644 ${zone} /var/named/example.net.zone")
        other.succeed("systemctl stop binds 2>/dev/null || true")
        other.succeed("systemd-run --unit=binds --collect named -f -c /var/named/named.conf")

    def write(line, change=""):
        # Somebody changes the zone where it is managed.
        serial = int(other.succeed("grep -oP 'SOA.*example.net. \\K[0-9]+(?= )' /var/named/example.net.zone")) + 1
        other.succeed(f"sed -i -E 's/(hostmaster.example.net.) [0-9]+ /\\1 {serial} /;{change}' /var/named/example.net.zone && echo '{line}' >> /var/named/example.net.zone")
        other.succeed("systemctl kill -s HUP binds")

    start_all()
    for node in [gate, other, home]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    # Without the key of this host the invite does not name the way through the link.
    def linked(_):
        return any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"])
    retry(linked, timeout_seconds=60)
    gate.wait_for_unit("uflosc-link.service")
    host = api("POST", "/hosts", {"name": "gate", "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
        "driver": "gateway", "endpoint": f"{GATE}:51820", "link_key": gate.succeed("uflosc-host key").strip(), "zones": ["example.org"]})["id"]
    gate.succeed(f"echo '{api('POST', '/invites', {'host': host})['invite']}' | uflosc-join")
    api("POST", "/records", {"name": "www.example.org", "data": {"type": "A", "address": "203.0.113.8"}})
    arrives("www.example.org", "A", "203.0.113.8", 90)

    def of(keys, **more):
        return {"zone": "example.net", "hosts": [host], "from": [OTHER], "keys": keys, **more}

    with subtest("nobody is there yet, and the host's own zone does not mind"):
        made = api("POST", "/copies", of([{}]))
        copy, key = made["copy"]["id"], made["secrets"][0]
        assert made["copy"]["hosts"][0]["address"] == GATE
        says("cannot be reached")
        assert copied()["serial"] is None
        assert ask("www.example.org", "A") == "203.0.113.8"
        home.succeed(f"dig @{GATE} example.net SOA | grep -q 'status: SERVFAIL'")

    with subtest("with a wrong key, an unknown one or none it does not get the zone"):
        # BIND never knows the key the host begins with: with that it would get the zone.
        wrong, secret = [home.succeed("head -c 32 /dev/urandom | base64 -w0") for _ in range(2)]
        right = {"name": "theirs", "algorithm": "hmac-sha256", "secret": secret}
        bind([right], ["theirs"], "theirs")
        says("does not know the key")
        api("PUT", f"/copies/{copy}", of([{**right, "secret": wrong}]))
        says("another secret")
        api("PUT", f"/copies/{copy}", of([]))
        says("refuses")
        assert copied()["serial"] is None and ask("example.net", "MX") == ""

    with subtest("with the right one it does, and others believe what it says"):
        assert api("PUT", f"/copies/{copy}", of([right]))["secrets"] == []
        arrives("example.net", "MX", "mail.example.net")
        says(None)
        ds = anchor(OTHER, "example.net")
        believed("example.net", "example.net", "MX", "mail.example.net", ds)
        retry(lambda _: str(copied()["serial"]) == ask("example.net", "SOA", OTHER).split()[2], timeout_seconds=60)
        assert copied()["checked_ms"] > 0
        assert ask("www.example.org", "A") == "203.0.113.8"

    with subtest("nothing is entered in it here, and the answer says where"):
        said = refused("/records", {"name": "new.example.net", "data": {"type": "A", "address": "203.0.113.1"}})
        assert said["field"] == "name" and OTHER in said["error"], said

    with subtest("a change comes at once, and only as what changed"):
        write("new A 203.0.113.11")
        arrives("new.example.net", "A", "203.0.113.11", 30)
        believed("example.net", "new.example.net", "A", "203.0.113.11", ds)
        other.succeed("journalctl -u binds -o cat | grep -q \"'example.net/IN': IXFR started\"")

    with subtest("nobody else says that there is something new, or gets the zone here"):
        for node, more in [(home, ""), (other, ""), (home, f"-y hmac-sha256:theirs:{right['secret']}")]:
            said = node.succeed(f"dig +time=2 +tries=1 +opcode=NOTIFY {more} @{GATE} example.net SOA || true")
            assert "status: NOERROR" not in said, said
        assert "203.0.113.9" not in home.succeed(f"dig +time=2 +tries=1 @{GATE} example.net AXFR || true")
        assert "203.0.113.9" not in other.succeed(f"dig +time=2 +tries=1 -y hmac-sha256:theirs:{right['secret']} @{GATE} example.net AXFR || true")

    with subtest("the key changes, and nothing is missed"):
        both = api("PUT", f"/copies/{copy}", of([{"name": "theirs"}, {"algorithm": "hmac-sha512"}]))
        new = both["secrets"][0]
        bind([right, new], ["theirs", new["name"]], new["name"])
        write("newer A 203.0.113.12")
        arrives("newer.example.net", "A", "203.0.113.12", 30)
        bind([new], [new["name"]], new["name"])
        api("PUT", f"/copies/{copy}", of([{"name": new["name"]}]))
        write("newest A 203.0.113.13")
        arrives("newest.example.net", "A", "203.0.113.13", 60)
        says(None)

    with subtest("a zone from Knot beside it, with a key of another kind"):
        made = api("POST", "/copies", {"zone": "example.com", "hosts": [host], "from": [HOME], "keys": [{"algorithm": "hmac-sha384"}]})
        knot = made["secrets"][0]
        fill = {"NAME": knot["name"], "ALGORITHM": knot["algorithm"], "SECRET": knot["secret"].replace("/", "\\/"), "GATE": GATE, "HOME": HOME}
        edits = ";".join(f"s/{name}/{value}/g" for name, value in fill.items())
        home.succeed("mkdir -p /run/knot /var/lib/knot && install -m 644 ${other} /var/lib/knot/example.com.zone")
        home.succeed(f"sed '{edits}' ${knots} > /root/knot.conf", "systemd-run --unit=knots --collect knotd -c /root/knot.conf")
        arrives("www.example.com", "A", "203.0.113.10", 90)
        believed("example.com", "www.example.com", "A", "203.0.113.10", anchor(HOME, "example.com"))
        says(None, "example.com")
        home.succeed("knotc -c /root/knot.conf zone-begin example.com && knotc -c /root/knot.conf zone-set example.com new 300 A 203.0.113.14 && knotc -c /root/knot.conf zone-commit example.com")
        arrives("new.example.com", "A", "203.0.113.14", 30)

    with subtest("no secret lies open, and the agent has no way to the name server"):
        assert gate.succeed("stat -c '%a %U' /var/lib/uflosc-dns").split() == ["700", "uflosc-dns"]
        gate.succeed("test -S /var/lib/uflosc-dns/control")
        for user in ["uflosc-host", "uflosc-ways", "nobody"]:
            gate.fail(f"runuser -u {user} -- ls /var/lib/uflosc-dns/control")
        gate.fail("runuser -u nobody -- cat /run/uflosc-dns/copies.json")
        said = json.dumps([api("GET", path) for path in ["/cloud", "/history", "/description", "/events"]])
        for secret in [key["secret"], right["secret"], new["secret"], knot["secret"], wrong]:
            assert secret not in said
            for node, where in [(gate, "/var/lib/uflosc-networks /var/lib/uflosc-host /var/lib/uflosc-dns /run/uflosc-dns"), (home, "/var/lib/uflosc /var/lib/private/uflosc")]:
                node.fail(f"grep -rqF -- '{secret}' {where} 2>/dev/null")
                node.fail(f"journalctl -o cat _SYSTEMD_UNIT=uflosc.service + _SYSTEMD_UNIT=uflosc-host.service + _SYSTEMD_UNIT=uflosc-dns.service | grep -qF -- '{secret}'")

    with subtest("without the other one it goes on, also after a restart"):
        # From now on it is to ask every 20 seconds, and to give up after 150.
        write("last A 203.0.113.15", "s/ 3600 600 604800 / 20 10 150 /")
        arrives("last.example.net", "A", "203.0.113.15", 30)
        other.succeed("systemctl stop binds")
        # At once: what came a moment ago is not lost either.
        gate.succeed("systemctl restart uflosc-dns")
        arrives("last.example.net", "A", "203.0.113.15", 10)
        says("cannot be reached")
        assert copied()["serial"] is not None and not copied()["expired"]
        believed("example.net", "last.example.net", "A", "203.0.113.15", ds)

    with subtest("but not longer than it was told, and it says so"):
        retry(lambda _: copied()["expired"], timeout_seconds=240)
        home.succeed(f"dig @{GATE} example.net SOA | grep -q 'status: SERVFAIL'")
        assert ask("www.example.org", "A") == "203.0.113.8" and ask("www.example.com", "A") == "203.0.113.10"

    with subtest("and comes back by itself"):
        other.succeed("systemd-run --unit=binds --collect named -f -c /var/named/named.conf")
        arrives("last.example.net", "A", "203.0.113.15", 300)
        says(None)
        found = [(one["about"]["kind"], one["state"]) for one in api("GET", "/events")]
        assert ("zone", "problem") in found and ("zone", "solved") in found

    with subtest("taken out, nothing is left of it"):
        api("DELETE", f"/copies/{copy}")
        retry(lambda _: "REFUSED" in home.succeed(f"dig @{GATE} example.net SOA || true"), timeout_seconds=60)
        gate.succeed(f"test ! -e /var/lib/uflosc-dns/{copy}.copy")
        assert ask("www.example.org", "A") == "203.0.113.8" and ask("www.example.com", "A") == "203.0.113.10"
  '';
}
