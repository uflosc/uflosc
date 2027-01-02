# SPDX-License-Identifier: AGPL-3.0-or-later
# A device elsewhere reports its address, as a router at home does: through a gateway, which passes on that and nothing else.
# Only its own name changes, the zone stays signed, and nothing of it is in the journal.
{ self, pkgs }:

let
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
in
{
  name = "uflosc-dyndns";

  nodes.gate = {
    imports = [ common ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
  };
  nodes.box = {
    environment.systemPackages = [ pkgs.curl pkgs.dig pkgs.unbound pkgs.ddclient ];
    networking.useNetworkd = true;
  };
  nodes.home = {
    imports = [ common ];
    uflosc.hypervisor.enable = true;
  };

  testScript = { nodes, ... }: ''
    import json
    import shlex

    API = "http://127.0.0.1:18110/api/v1"
    GATE = "${nodes.gate.networking.primaryIPAddress}"
    HOME = "${nodes.home.networking.primaryIPAddress}"
    BOX = "${nodes.box.networking.primaryIPAddress}"
    DYN = f"--resolve dyn.example.org:443:{GATE} --resolve dyn.example.org:80:{GATE}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def device(name):
        return next(one for one in api("GET", "/cloud")["dynamics"] if one["name"] == name)

    def reports(of, query, password=None):
        # As a router does: everything in the address, the user and the password too.
        who = f"{of['dynamic']['user']}:{password or of['password']}"
        said = box.succeed(f"curl -sSk {DYN} -w ' %{{http_code}}' 'https://{who}@dyn.example.org/nic/update?{query}'")
        text, status = said.rsplit(" ", 1)
        return text if status == "200" else f"{text} {status}"

    def ask(name, kind):
        return box.succeed(f"dig +time=2 +tries=1 +short @{GATE} {name} {kind} || true").strip()

    def leads(name, kind, to):
        retry(lambda _: ask(name, kind) == to, timeout_seconds=40)

    def journal():
        return int(home.succeed("wc -l < /var/lib/uflosc/events.jsonl"))

    start_all()
    for node in [gate, box, home]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    def linked(_):
        return any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"])
    retry(linked, timeout_seconds=60)
    gate.wait_for_unit("uflosc-link.service")
    host = api("POST", "/hosts", {"name": "gate", "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
        "driver": "gateway", "endpoint": f"{GATE}:51820", "link_key": gate.succeed("uflosc-host key").strip(), "zones": ["example.org"]})["id"]
    gate.succeed(f"echo '{api('POST', '/invites', {'host': host})['invite']}' | uflosc-join")
    api("PUT", "/updates", {"name": "dyn.example.org", "host": host})
    first = api("POST", "/dynamics", {"name": "home.example.org"})
    second = api("POST", "/dynamics", {"name": "cabin.example.org"})
    leads("dyn.example.org", "A", GATE)
    box.wait_until_succeeds(f"curl -sk {DYN} https://dyn.example.org/nic/update | grep -q badauth", timeout=90)
    assert api("GET", "/cloud")["updates"]["listens"]

    def believed(name, kind, says):
        box.succeed(f"printf 'server:\n  trust-anchor: \"example.org. DS {ds}\"\nstub-zone:\n  name: example.org\n  stub-addr: {GATE}\n' > /tmp/unbound.conf")
        box.succeed(f"unbound-host -C /tmp/unbound.conf -v -t {kind} {name} > /tmp/said; grep -F '(secure)' /tmp/said | grep -F '{says}' || {{ cat /tmp/said; false; }}")

    ds = next(one for one in api("GET", "/cloud")["zones"] if one["name"] == "example.org")["ds"]

    with subtest("its address is in the zone, signed, and for a short time"):
        assert reports(first, "hostname=home.example.org&myip=9.9.9.9,2620:fe::9") == "good 9.9.9.9,2620:fe::9"
        leads("home.example.org", "A", "9.9.9.9")
        leads("home.example.org", "AAAA", "2620:fe::9")
        believed("home.example.org", "A", "9.9.9.9")
        assert " 60\tIN\tA\t9.9.9.9" in box.succeed(f"dig +noall +answer @{GATE} home.example.org A").replace("\t60\t", " 60\t")
        assert reports(first, "hostname=home.example.org&myip=9.9.9.9,2620:fe::9") == "nochg 9.9.9.9,2620:fe::9"

    with subtest("only IPv6, as behind many providers"):
        assert reports(first, "hostname=home.example.org&myip=,2620:fe::10") == "good 2620:fe::10"
        leads("home.example.org", "AAAA", "2620:fe::10")
        assert ask("home.example.org", "A") == ""

    with subtest("what nobody reaches is not taken, and the designer learns why"):
        for inside in ["192.168.178.20", "100.64.0.5", "fd00::5", "<ipaddr>"]:
            assert reports(first, f"hostname=home.example.org&myip={inside.replace('<', '%3C').replace('>', '%3E')}") == "911", inside
        # Without one it is where it comes from, as the gateway says, whatever the device claims.
        said = box.succeed(f"curl -sSk {DYN} -H 'X-Forwarded-For: 9.9.9.1' 'https://{first['dynamic']['user']}:{first['password']}@dyn.example.org/nic/update?hostname=home.example.org'")
        assert said == "911" and BOX in device("home.example.org")["problem"], device("home.example.org")
        assert device("home.example.org")["ipv6"] == "2620:fe::10"

    with subtest("a wrong access, another's and one taken back"):
        assert reports(first, "hostname=home.example.org&myip=9.9.9.9", "guessed") == "badauth 401"
        assert reports(first, "hostname=cabin.example.org&myip=9.9.9.9") == "nohost"
        assert reports(first, "hostname=www.example.org&myip=9.9.9.9") == "nohost"
        assert ask("cabin.example.org", "A") == "" and ask("www.example.org", "A") == ""
        assert reports(second, "hostname=cabin.example.org&myip=9.9.9.20") == "good 9.9.9.20"
        leads("cabin.example.org", "A", "9.9.9.20")
        renewed = api("POST", f"/dynamics/{second['dynamic']['id']}/password")
        assert reports(second, "hostname=cabin.example.org&myip=9.9.9.21") == "badauth 401"
        assert reports(renewed, "hostname=cabin.example.org&myip=9.9.9.21") == "good 9.9.9.21"
        api("DELETE", f"/dynamics/{second['dynamic']['id']}")
        assert reports(renewed, "hostname=cabin.example.org&myip=9.9.9.22") == "badauth 401"
        leads("cabin.example.org", "A", "")

    with subtest("a program others wrote gets along with it"):
        config = f"protocol=dyndns2\nssl=yes\nssl_ca_file=/tmp/ca.pem\nuse=ip\nip=9.9.9.30\nserver=dyn.example.org\nlogin={first['dynamic']['user']}\npassword={first['password']}\nhome.example.org\n"
        gate.succeed("test -s /var/lib/uflosc-ways/pki/authorities/local/root.crt")
        ca = gate.succeed("cat /var/lib/uflosc-ways/pki/authorities/local/root.crt")
        box.succeed(f"printf '%s' {shlex.quote(ca)} > /tmp/ca.pem; echo '{GATE} dyn.example.org' > /tmp/hosts; mount --bind /tmp/hosts /etc/hosts")
        box.succeed(f"umask 077; printf '%s' {shlex.quote(config)} > /tmp/ddclient.conf")
        print(box.succeed("timeout 60 ddclient -verbose -file /tmp/ddclient.conf -cache /tmp/ddclient.cache 2>&1 | sed -E 's/Basic .*/Basic …/'"))
        leads("home.example.org", "A", "9.9.9.30")

    with subtest("nothing else is there from outside"):
        def status(url, more=""):
            return box.succeed(f"curl -sk {DYN} -o /dev/null -w '%{{http_code}}' {more} '{url}' || true")
        for path in ["/", "/api/v1/cloud", "/api/v1/login", "/nic/update/", "/nic/update/../../api/v1/cloud", "//nic/update", "/agents", "/nic/%75pdate/x"]:
            assert status(f"https://dyn.example.org{path}", "--path-as-is") == "404", path
        for method in ["POST", "PUT", "DELETE", "OPTIONS"]:
            assert status("https://dyn.example.org/nic/update", f"-X {method}") == "404", method
        for port in [18110, 18111, 18112]:
            for node in [HOME, GATE]:
                box.fail(f"curl -s -m 3 http://{node}:{port}/nic/update")

    with subtest("a hundred reports leave nothing in the journal, and too many are refused"):
        before = journal()
        said = box.succeed(f"for i in $(seq 1 100); do curl -sSk {DYN} 'https://{first['dynamic']['user']}:{first['password']}@dyn.example.org/nic/update?hostname=home.example.org&myip=9.9.8.'$i; echo; done").split("\n")
        assert journal() == before
        good = [line for line in said if line.startswith("good")]
        assert 4 <= len(good) < 40 and "abuse" in said, said
        kept = device("home.example.org")["ipv4"]
        assert reports(first, f"hostname=home.example.org&myip={kept}").startswith("nochg")
        leads("home.example.org", "A", kept)
        believed("home.example.org", "A", kept)

    with subtest("no password lies open"):
        said = json.dumps([api("GET", path) for path in ["/cloud", "/history", "/description", "/events"]])
        for password in [first["password"], second["password"], renewed["password"]]:
            assert password not in said
            home.fail(f"grep -rqF -- '{password}' /var/lib/uflosc")
            gate.fail(f"grep -rqF -- '{password}' /var/lib/uflosc-networks /var/lib/uflosc-ways /run/uflosc-ways")
            for node in [home, gate]:
                node.fail(f"journalctl -o cat _SYSTEMD_UNIT=uflosc.service + _SYSTEMD_UNIT=uflosc-host.service + _SYSTEMD_UNIT=uflosc-ways.service | grep -qF -- '{password}'")
        assert home.succeed("stat -c %a /var/lib/uflosc/addresses.json").strip() == "600"

    with subtest("without the management layer the address stays, and after a restart too"):
        home.succeed("systemctl stop uflosc")
        assert reports(first, "hostname=home.example.org&myip=9.9.9.40").endswith("502")
        assert ask("home.example.org", "A") == kept
        home.succeed("systemctl start uflosc")
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
        assert device("home.example.org")["ipv4"] == kept
        box.wait_until_succeeds(f"curl -sk {DYN} https://dyn.example.org/nic/update | grep -q badauth", timeout=60)

    with subtest("taken away, nobody answers there"):
        api("DELETE", "/updates")
        retry(lambda _: status("https://dyn.example.org/nic/update") != "401", timeout_seconds=40)
        leads("dyn.example.org", "A", "")
        assert ask("home.example.org", "A") == kept
  '';
}
