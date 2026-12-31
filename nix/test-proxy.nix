# SPDX-License-Identifier: AGPL-3.0-or-later
# A mail server behind a port of a gateway, with a running kernoid: with the PROXY protocol it writes down who really
# connected, without it the gateway, and nobody outside gives themselves another address. The machine links itself to the
# gateway, so this needs no KVM in the machines of the test.
{ self, kernoid, pkgs }:

let
  password = "a password for this test only";
  # `deliver HOST PORT SUBJECT [FORGED]` hands in a message and prints what the server said, until it is done or closes.
  # What is forged goes first, before the server says anything, as the PROXY protocol has it.
  deliver = pkgs.writers.writePython3Bin "deliver" { doCheck = false; } ''
    import socket
    import sys

    host, port, subject, forged = (sys.argv[1:] + [""])[:4]
    first = {
        "": b"",
        "1": b"PROXY TCP4 203.0.113.9 198.51.100.1 40000 25\r\n",
        "2": b"\r\n\r\n\0\r\nQUIT\n\x21\x11\0\x0c" + bytes([203, 0, 113, 9, 198, 51, 100, 1, 0x9c, 0x40, 0, 25]),
    }[forged]
    said = []
    try:
        with socket.create_connection((host, int(port)), timeout=60) as connection:
            lines = connection.makefile("rb")

            def answer():
                while True:
                    line = lines.readline()
                    if not line:
                        raise ConnectionError("closed")
                    if line[3:4] != b"-":
                        said.append(line.decode(errors="replace").strip())
                        return

            connection.sendall(first)
            answer()
            for line in ["EHLO client.example", "MAIL FROM:<bob@client.example>", "RCPT TO:<alice@firma.test>", "DATA",
                         f"From: bob@client.example\r\nTo: alice@firma.test\r\nSubject: {subject}\r\n\r\nHello\r\n.", "QUIT"]:
                connection.sendall(line.encode() + b"\r\n")
                answer()
            # An answer to what was forged comes before the others: whatever is left.
            answer()
    except OSError as error:
        said.append(str(error))
    print("\n".join(said))
  '';
in
{
  name = "uflosc-proxy";

  nodes.gate = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    uflosc.gateway.enable = true;
  };
  # For its management layer alone.
  nodes.home = { nodes, ... }: {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    virtualisation.memorySize = 2048;
    uflosc.hypervisor = { enable = true; agentsUrl = "http://${nodes.home.networking.primaryIPAddress}:18111"; };
  };
  nodes.mail = {
    imports = [ self.nixosModules.machine kernoid.nixosModules.kernoid ];
    virtualisation = { memorySize = 2048; diskSize = 4096; };
    users.users.ada = { isNormalUser = true; };
    uflosc.machine = { enable = true; user = "ada"; };
    networking.hosts."127.0.0.1" = [ "login.kernoid.test" ];
    environment.etc."kernoid/secrets.env" = {
      mode = "0400";
      text = "KERNOID__ENCRYPTION__MAIN_KEY=000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    };
    services.kernoid = {
      enable = true;
      environmentFiles = [ "/etc/kernoid/secrets.env" ];
      openFirewall = true;
      bootstrap = { host = "login.kernoid.test"; domain = "firma.test"; administrator = "alice@firma.test"; };
      settings = {
        blob.kind = "folder";
        http = { public_scheme = "http"; public_port = 8080; };
        smtp = { hostname = "mail.kernoid.test"; listen = "0.0.0.0:25"; };
      };
    };
    # As docs/hypervisor.md says: the gateway is believed once its port says who connects.
    specialisation.believes.configuration.services.kernoid.settings.mail.trusted_proxies = [ "10.201.0.0/16" ];
  };
  nodes.client.environment.systemPackages = [ deliver ];

  testScript = { nodes, ... }: ''
    import json
    import re

    API = "http://127.0.0.1:18110/api/v1"
    ARCH = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}"
    GATE, GATE6 = "${nodes.gate.networking.primaryIPAddress}", "${nodes.gate.networking.primaryIPv6Address}"
    CLIENT, CLIENT6 = "${nodes.client.networking.primaryIPAddress}", "${nodes.client.networking.primaryIPv6Address}"
    MAIL = "${nodes.mail.networking.primaryIPAddress}"
    FORGED = "203.0.113.9"
    # The gateway says at one of its ports who connects, and at the other not.
    SAYS, SILENT = 25, 2525


    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None


    def found(what, text):
        it = re.search(what, text)
        assert it, text
        return it.group(1)


    def host(name, driver, endpoint=None, key=None):
        return api("POST", "/hosts", {"name": name, "system": "linux", "arch": ARCH, "driver": driver, "endpoint": endpoint, "link_key": key})["id"]


    def deliver(subject, port, forged="", at=GATE):
        said = client.succeed(f"deliver {at} {port} {subject} {forged}").strip()
        print(f"{subject}: {said}")
        return said


    def jmap(calls):
        body = json.dumps({"using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"], "methodCalls": calls})
        said = mail.succeed(f"curl -sSf -u 'alice@firma.test:${password}' -H 'content-type: application/json' -d '{body}' {session['apiUrl']}")
        return json.loads(said)["methodResponses"]


    def arrived():
        """Whom kernoid took for the sender of each message."""
        got = jmap([
            ["Email/query", {"accountId": account}, "a"],
            ["Email/get", {"accountId": account, "properties": ["subject", "header:Received:asRaw:all"],
                           "#ids": {"resultOf": "a", "name": "Email/query", "path": "/ids"}}, "b"],
        ])
        return {it["subject"]: found(r"\[(?:IPv6:)?([0-9a-f.:]+)\]", it["header:Received:asRaw:all"][0]) for it in got[1][1]["list"]}


    def sender_of(subject):
        retry(lambda _: subject in arrived(), timeout_seconds=30)
        return arrived()[subject]


    start_all()
    for node in [gate, home, mail, client]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep '\"home\":\"'", timeout=60)
    mail.wait_for_unit("kernoid.service")
    mail.wait_for_open_port(25)
    mail.wait_until_succeeds("test -s /var/lib/kernoid/bootstrap")

    with subtest("a mail server, and a gateway with two ports that lead to it"):
        def id_in(text):
            return found(r"([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})", text)
        tenant = id_in(mail.succeed(f"kernoid-admin tenant list {id_in(mail.succeed('kernoid-admin instance list'))}"))
        alice = id_in(mail.succeed(f"kernoid-admin account list {tenant}"))
        mail.succeed(f"printf %s '${password}' | kernoid-admin account password {alice}")
        session = json.loads(mail.succeed("curl -sSfL -u 'alice@firma.test:${password}' http://login.kernoid.test:8080/.well-known/jmap"))
        account = session["primaryAccounts"]["urn:ietf:params:jmap:mail"]

        gate.wait_for_unit("uflosc-link.service")
        gateway = host("gate", "gateway", f"{GATE}:51820", gate.succeed("uflosc-host key").strip())
        invite = api("POST", "/invites", {"host": gateway})["invite"]
        gate.succeed(f"echo '{invite}' | uflosc-join")
        elsewhere = host("elsewhere", "omaflake")
        inside = api("POST", "/networks", {"name": "inside", "cidr": None})["id"]
        vm = api("POST", "/vms", {
            "name": "mail", "system": "nixos", "arch": ARCH, "cpus": 1, "memory_mib": 2048, "disk_gib": 4, "host": elsewhere,
            "recipe": "test.nixos.small", "networks": [inside], "ssh_keys": [], "ports": [
                {"host": gateway, "outside": SAYS, "inside": 25, "proxy": True}, {"host": gateway, "outside": SILENT, "inside": 25}],
        })
        invite = api("POST", "/invites", {"vm": vm["id"]})["invite"]
        mail.succeed(f"echo '{invite}' > /tmp/invite; chmod 644 /tmp/invite")
        mail.succeed("runuser -l ada -c 'uflosc-agent join < /tmp/invite'")
        client.wait_until_succeeds(f"deliver {GATE} {SILENT} first | grep '250 2.0.0'", timeout=120)

    with subtest("without the switch it is as before: the server sees the gateway"):
        assert "250 2.0.0" in deliver("silent", SILENT)
        assert sender_of("silent").startswith("10.201."), arrived()

    with subtest("whom kernoid does not believe cannot say who they are"):
        assert "\n50" in deliver("silent-forged", SILENT, "1")
        assert "\n50" in deliver("direct-forged", 25, "1", at=MAIL)
        # Switched on first, before kernoid knows about it, nobody is mistaken for somebody else.
        assert "\n50" in deliver("too-early", SAYS)

    with subtest("with the switch it sees who connects, over IPv4 and IPv6"):
        mail.succeed("/run/booted-system/specialisation/believes/bin/switch-to-configuration test")
        mail.wait_for_open_port(25)
        assert "250 2.0.0" in deliver("says", SAYS)
        assert sender_of("says") == CLIENT, arrived()
        assert "250 2.0.0" in deliver("says6", SAYS, at=GATE6)
        assert sender_of("says6") == CLIENT6, arrived()

    with subtest("nobody outside gives themselves another address"):
        for version in ["1", "2"]:
            deliver(f"says-forged-{version}", SAYS, version)
            deliver(f"direct-forged-{version}", 25, version, at=MAIL)
        assert "\n50" in deliver("again", SAYS, "1")
        assert "250 2.0.0" in deliver("last", SAYS)
        assert sender_of("last") == CLIENT, arrived()
        assert FORGED not in arrived().values(), arrived()

    with subtest("a port without the switch is closed to them, but for who forges: so the switch belongs at each such port"):
        assert "250" not in deliver("silent-believed", SILENT)
        assert "250 2.0.0" in deliver("silent-believed-forged", SILENT, "1")
        assert sender_of("silent-believed-forged") == FORGED, arrived()
        print(arrived())
  '';
}
