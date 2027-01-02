# SPDX-License-Identifier: AGPL-3.0-or-later
# A gateway whose address changes tells providers elsewhere: one over the web, and BIND by an update of DNS. Both are programs
# uflosc has nothing to do with. What they refuse is not asked again and again, and no password is found where it should not be.
{ self, pkgs }:

let
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
  tls = pkgs.runCommand "provider-tls" { nativeBuildInputs = [ pkgs.openssl ]; } ''
    mkdir $out && cd $out
    openssl req -x509 -newkey rsa:2048 -nodes -days 7300 -subj /CN=test -keyout ca.key -out ca.pem \
      -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign
    openssl req -newkey rsa:2048 -nodes -subj /CN=dyn.example.net -keyout key.pem -out request.pem
    printf 'subjectAltName=DNS:dyn.example.net\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n' > more
    openssl x509 -req -in request.pem -CA ca.pem -CAkey ca.key -CAcreateserial -days 7300 -extfile more -out cert.pem
  '';
  # What a provider does, as far as it can be seen from outside. What it answers is in a file.
  provider = pkgs.writers.writePython3 "provider" { flakeIgnore = [ "E501" ]; } ''
    import base64
    import http.server
    import ssl
    import time


    class Provider(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            said = self.headers.get("Authorization", "").removeprefix("Basic ")
            right = base64.b64decode(said).decode() == open("/run/provider/access").read().strip()
            answer = open("/run/provider/answer").read().strip() if right else "badauth"
            with open("/run/provider/asked", "a") as file:
                print(time.time(), self.path, self.headers.get("User-Agent"), answer, file=file, flush=True)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(answer.encode())


    server = http.server.ThreadingHTTPServer(("", 443), Provider)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain("${tls}/cert.pem", "${tls}/key.pem")
    server.socket = context.wrap_socket(server.socket, server_side=True)
    server.serve_forever()
  '';
  zone = pkgs.writeText "example.net.zone" ''
    $TTL 300
    @ SOA ns.example.net. hostmaster.example.net. 1 3600 600 86400 300
    @ NS ns.example.net.
    ns A 9.9.9.2
    gate A 9.9.9.99
    gate AAAA 2620:fe::99
    other A 9.9.9.98
  '';
  named = pkgs.writeText "named.conf" ''
    options {
      directory "/var/named";
      pid-file none;
      session-keyfile "/var/named/session.key";
      listen-on { any; };
      recursion no;
      dnssec-validation no;
    };
    include "/var/named/key.conf";
    zone "example.net" {
      type primary; file "/var/named/example.net.zone";
      update-policy { grant theirs name gate.example.net. A AAAA; };
    };
  '';
in
{
  name = "uflosc-announce";

  nodes.gate = {
    imports = [ common ];
    uflosc.gateway.enable = true;
    security.pki.certificateFiles = [ "${tls}/ca.pem" ];
    networking.hosts."9.9.9.2" = [ "dyn.example.net" ];
  };
  nodes.box = {
    environment.systemPackages = [ pkgs.bind pkgs.dig ];
    networking.useNetworkd = true;
    networking.firewall.enable = false;
  };
  nodes.home = {
    imports = [ common ];
    uflosc.hypervisor.enable = true;
  };

  testScript = ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    HOME, BOX = "9.9.9.1", "9.9.9.2"
    PASSWORD, WRONG = "a pass:word of theirs", "not the one of theirs"
    SECRET = "dGhlIHNlY3JldCBvZiB0aGUgb3RoZXIgc2lkZSwgMzI="
    OTHER = "YW5vdGhlciBzZWNyZXQsIHdoaWNoIGlzIHdyb25nIQ=="

    def call(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        return home.execute(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")

    def api(method, path, body=None):
        status, said = call(method, path, body)
        assert status == 0, said
        return json.loads(said) if said else None

    def one(id):
        return next(one for one in api("GET", "/cloud")["announcements"] if one["id"] == id)

    def until(id, what, most=100):
        try:
            retry(lambda _: what(one(id)), timeout_seconds=most)
        except Exception:
            print(one(id))
            raise
        return one(id)

    def asked():
        return box.succeed("cat /run/provider/asked 2>/dev/null || true").splitlines()

    def theirs(kind="A", name="gate.example.net"):
        return box.succeed(f"dig +short @127.0.0.1 {name} {kind}").split()

    def moves(before, after):
        gate.succeed(f"ip address add {after}/24 dev eth1; ip route replace 192.0.2.0/24 dev eth1 src {after}")
        if before:
            gate.succeed(f"ip address del {before}/24 dev eth1")

    start_all()
    for node, address in [(home, HOME), (box, BOX)]:
        node.wait_for_unit("multi-user.target")
        node.succeed(f"ip address add {address}/24 dev eth1")
    gate.wait_for_unit("multi-user.target")
    moves(None, "9.9.9.20")
    box.succeed("mkdir -p /run/provider /var/named", "install -m 644 ${zone} /var/named/example.net.zone",
        f"echo 'me:{PASSWORD}' > /run/provider/access; echo good > /run/provider/answer",
        f"echo 'key theirs {{ algorithm hmac-sha256; secret \"{SECRET}\"; }};' > /var/named/key.conf",
        "systemd-run --unit=provider --collect ${provider}",
        "systemd-run --unit=binds --collect $(command -v named) -f -c ${named}")
    box.wait_for_open_port(443)
    box.wait_for_open_port(53)
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    retry(lambda _: any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"]), timeout_seconds=60)
    me = api("GET", "/cloud")["hosts"][0]
    api("PUT", f"/hosts/{me['id']}", {"name": me["name"], "system": "linux", "arch": me["arch"], "driver": "hypervisor", "endpoint": f"{HOME}:51820"})
    gate.wait_for_unit("uflosc-link.service")
    plan = {"name": "gate", "system": "linux", "arch": me["arch"], "driver": "gateway", "endpoint": "9.9.9.20:51820",
        "link_key": gate.succeed("uflosc-host key").strip()}
    host = api("POST", "/hosts", plan)["id"]
    gate.succeed(f"echo '{api('POST', '/invites', {'host': host})['invite']}' | uflosc-join")

    web = {"host": host, "name": "gate.example.com", "web": {"url": "https://dyn.example.net/nic/update", "user": "me", "password": PASSWORD}}
    dns = {"host": host, "name": "gate.example.net", "dns": {"server": BOX, "zone": "example.net", "key": {"name": "theirs", "secret": SECRET}}}

    with subtest("only for a host whose address changes"):
        assert call("POST", "/announcements", web)[0] != 0
        api("PUT", f"/hosts/{host}", {**plan, "changing": True})

    with subtest("a provider over the web is told once"):
        first = api("POST", "/announcements", web)["announcement"]["id"]
        said = until(first, lambda one: one["told_ms"])
        assert said["addresses"] == ["9.9.9.20"] and said["problem"] is None, said
        line = asked()
        assert len(line) == 1 and "/nic/update?hostname=gate.example.com&myip=9.9.9.20 uflosc/" in line[0], line

    with subtest("a name server too, and nothing else there changes"):
        second = api("POST", "/announcements", dns)["announcement"]["id"]
        until(second, lambda one: one["told_ms"])
        assert (theirs(), theirs("AAAA"), theirs(name="other.example.net")) == (["9.9.9.20"], [], ["9.9.9.98"])

    with subtest("both hear of another address, and not more than once"):
        moves("9.9.9.20", "9.9.9.21")
        until(first, lambda one: one["addresses"] == ["9.9.9.21"])
        until(second, lambda one: one["addresses"] == ["9.9.9.21"])
        assert theirs() == ["9.9.9.21"]
        gate.succeed("systemctl restart uflosc-host")
        gate.sleep(75)
        assert len(asked()) == 2, asked()

    with subtest("also while nobody reaches the management layer"):
        home.succeed("systemctl stop uflosc")
        moves("9.9.9.21", "9.9.9.22")
        box.wait_until_succeeds("dig +short @127.0.0.1 gate.example.net A | grep -qx 9.9.9.22", timeout=100)
        box.wait_until_succeeds("grep -q myip=9.9.9.22 /run/provider/asked", timeout=100)
        home.succeed("systemctl start uflosc")
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)

    with subtest("a withdrawn access: it stops, says so, and goes on when that was changed"):
        box.succeed(f"echo 'me:{WRONG}' > /run/provider/access")
        moves("9.9.9.22", "9.9.9.23")
        said = until(first, lambda one: one["stopped"])
        assert "user name or the password (badauth)" in said["problem"] and said["addresses"] == ["9.9.9.22"], said
        count = len(asked())
        gate.sleep(75)
        assert len(asked()) == count, "it is not asked again and again"
        # Whoever sends it elsewhere does not get the password along.
        assert call("PUT", f"/announcements/{first}", {**web, "web": {"url": "https://else.example.net/", "user": "me"}})[0] != 0
        api("PUT", f"/announcements/{first}", {**web, "web": {**web["web"], "password": WRONG}})
        until(first, lambda one: one["addresses"] == ["9.9.9.23"] and not one["stopped"] and one["problem"] is None)

    with subtest("trouble over there is not made worse"):
        box.succeed("echo 911 > /run/provider/answer")
        until(second, lambda one: one["addresses"] == ["9.9.9.23"])
        moves("9.9.9.23", "9.9.9.24")
        said = until(first, lambda one: one["problem"])
        assert "has trouble (911)" in said["problem"] and not said["stopped"], said
        count = len(asked())
        gate.sleep(75)
        assert len(asked()) == count

    with subtest("a name server that does not take the key, or the name"):
        until(second, lambda one: one["addresses"] == ["9.9.9.24"])
        for key, name, why in [({"name": "theirs", "secret": OTHER}, "gate", "does not take the key"),
                ({"name": "nobodys", "secret": SECRET}, "gate", "does not take the key"),
                ({"name": "theirs", "secret": SECRET}, "other", "may not change the name")]:
            api("PUT", f"/announcements/{second}", {**dns, "name": f"{name}.example.net", "dns": {**dns["dns"], "key": key}})
            said = until(second, lambda one: one["problem"] and why in one["problem"])
            assert said["told_ms"] is None, said
        assert (theirs(), theirs(name="other.example.net")) == (["9.9.9.24"], ["9.9.9.98"])

    with subtest("nobody finds a password"):
        told = gate.succeed("cat /var/lib/uflosc-host/told.json /var/lib/uflosc-link/link.json 2>/dev/null || cat /var/lib/uflosc-host/told.json")
        cloud = json.dumps([api("GET", "/cloud"), api("GET", "/history"), api("GET", "/description")])
        for secret in [PASSWORD, WRONG, SECRET, OTHER]:
            assert secret not in told and secret not in cloud
            home.fail(f"grep -rqF -- '{secret}' /var/lib/uflosc")
            for node in [home, gate]:
                node.fail(f"journalctl -o cat | grep -v curl | grep -qF -- '{secret}'")

    with subtest("taken out, it is over"):
        api("DELETE", f"/announcements/{first}")
        api("DELETE", f"/announcements/{second}")
        api("PUT", f"/hosts/{host}", {**plan, "changing": False})
        assert api("GET", "/cloud")["announcements"] == []
  '';
}
