# SPDX-License-Identifier: AGPL-3.0-or-later
# A name server that is not ours answers for a zone as well: BIND, which shares no code with us. The entry for DNSSEC is
# only shown once it answers with the signatures of the cloud.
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
    environment.systemPackages = [ pkgs.dig pkgs.bind ];
    uflosc.hypervisor.enable = true;
    networking.hosts.${nodes.other.networking.primaryIPAddress} = [ "ns.example.net" ];
  };

  testScript = { nodes, ... }: ''
    import json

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
  '';
}
