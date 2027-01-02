# SPDX-License-Identifier: AGPL-3.0-or-later
# A machine at home that leaves for the internet through a gateway, as a mail server has to: others see the address of the
# gateway and never the one of its own host, whatever happens on the way. It gets its own certificate behind the gateway,
# which has the ports 80 and 443 itself, and hears who connects.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  lib = pkgs.lib;
  acme = "${pkgs.path}/nixos/tests/common/acme/server";
  # On the internet, as everybody else: these addresses are private in no plan.
  address = { gate = "9.9.9.1"; home = "9.9.9.2"; far = "9.9.9.3"; acme = "9.9.9.4"; };
  common = name: {
    networking.useNetworkd = true;
    networking.interfaces.eth1.ipv4.addresses = [ { address = address.${name}; prefixLength = 24; } ];
  };
  # Says what it was told, one line for each connection.
  listens = port: {
    wantedBy = [ "multi-user.target" ];
    serviceConfig.ExecStart = "${lib.getExe pkgs.socat} -T 5 TCP4-LISTEN:${toString port},reuseaddr,fork SYSTEM:'read line; echo \"$line\" >> /run/said-${toString port}; echo heard'";
  };
  guest = self.lib.guest system [
    ({ config, pkgs, ... }: {
      networking.firewall.allowedTCPPorts = [ 25 80 465 ];
      networking.hosts.${address.acme} = [ "acme.test" ];
      environment.systemPackages = [ pkgs.curl pkgs.netcat ];
      security.acme = {
        acceptTerms = true;
        defaults = { email = "postmaster@example.org"; server = "https://acme.test/dir"; };
        # Its own port 80 answers the authority, and the key stays when the certificate is renewed: a TLSA record names it.
        certs."mail.example.org" = { listenHTTP = ":80"; extraLegoRenewFlags = [ "--reuse-key" ]; validMinDays = 3650; };
      };
      security.pki.certificateFiles = [ (import "${pkgs.path}/nixos/tests/common/acme/server/snakeoil-certs.nix").ca.cert ];
      # Only when the test asks.
      systemd.timers."acme-renew-mail.example.org".enable = false;
      systemd.services.hears = listens 25;
      systemd.services.tls = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.Restart = "always";
        script = let at = config.security.acme.certs."mail.example.org".directory; in
          "exec ${lib.getExe pkgs.openssl} s_server -quiet -accept 465 -cert ${at}/fullchain.pem -key ${at}/key.pem";
      };
    })
  ];
in
{
  name = "uflosc-leaving";

  nodes.gate = {
    imports = [ self.nixosModules.hypervisor (common "gate") ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
    environment.systemPackages = [ pkgs.netcat pkgs.curl ];
  };
  nodes.home = {
    imports = [ self.nixosModules.hypervisor (common "home") ];
    virtualisation = { cores = 4; memorySize = 4096; diskSize = 16384; qemu.options = [ "-cpu host" ]; };
    uflosc.hypervisor = { enable = true; images."test.nixos.small" = guest; };
  };
  # Somebody else on the internet: another mail server.
  nodes.far = {
    imports = [ (common "far") ];
    networking.firewall.enable = false;
    environment.systemPackages = [ pkgs.netcat pkgs.dig pkgs.openssl ];
    systemd.services = lib.genAttrs [ "sees-25" "sees-26" ] (name: {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${lib.getExe pkgs.socat} -T 5 TCP4-LISTEN:${lib.removePrefix "sees-" name},reuseaddr,fork SYSTEM:'echo \"$SOCAT_PEERADDR\" | tee -a /run/${name}'";
    });
  };
  # The authority for the certificate.
  nodes.acme = {
    imports = [ acme (common "acme") ];
    networking.hosts.${address.gate} = [ "mail.example.org" ];
  };

  testScript = { nodes, ... }: ''
    import json
    import shlex
    import time

    API = "http://127.0.0.1:18110/api/v1"
    GATE, HOME, FAR = "${address.gate}", "${address.home}", "${address.far}"
    FAR_INSIDE = "${nodes.far.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d {shlex.quote(json.dumps(body))}" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def at(vm, command):
        return f"ssh -n -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=5 root@{address(vm)} {shlex.quote(command)}"

    def address(vm):
        return vm["interfaces"][0]["address"]

    def seen(vm, port=25, to=FAR):
        # As whom the other side sees it; nothing: it does not get there.
        return home.succeed(at(vm, f"nc -w 4 {to} {port} < /dev/null || true")).strip()

    def leaves_as(vm, whom, port=25, seconds=60):
        retry(lambda _: seen(vm, port) == whom, timeout_seconds=seconds)

    start_all()
    for node in [gate, home, far, acme]:
        node.wait_for_unit("multi-user.target")
    acme.wait_for_open_port(443)
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q test.nixos.small", timeout=90)
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=60)
    home.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
    key = home.succeed("cat /root/key.pub").strip()

    here = api("GET", "/cloud")["home"]
    arch = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}"
    gate.wait_for_unit("uflosc-link.service")
    gateway = api("POST", "/hosts", {"name": "gate", "system": "linux", "arch": arch, "driver": "gateway",
        "endpoint": f"{GATE}:51820", "link_key": gate.succeed("uflosc-host key").strip(), "zones": ["example.org"]})["id"]
    gate.succeed(f"echo '{api('POST', '/invites', {'host': gateway})['invite']}' | uflosc-join")
    def online(_):
        agents = api("GET", "/cloud")["host_agents"]
        return len(agents) == 2 and all(agent["online"] and not agent["facts"]["problem"] for agent in agents)
    retry(online, timeout_seconds=90)
    inside = api("POST", "/networks", {"name": "inside"})

    def wish(name, **more):
        return {"name": name, "system": "nixos", "arch": arch, "cpus": 1, "memory_mib": 768, "disk_gib": 4, "host": here,
            "recipe": "test.nixos.small", "networks": [inside["id"]], "ssh_keys": [key], **more}

    def machine(wanted):
        vm = api("POST", "/vms", wanted)
        api("PUT", f"/vms/{vm['id']}/power", {"on": True})
        return vm

    server = wish("mail", leaves_through=gateway, ways=[{"name": "mail.example.org", "port": 80, "host": gateway}],
        ports=[{"host": gateway, "outside": 25, "inside": 25, "proxy": True}, {"host": gateway, "outside": 465, "inside": 465}])
    mail = machine(server)
    web = machine(wish("web"))
    for vm in [mail, web]:
        home.wait_until_succeeds(at(vm, "true"), timeout=240)

    with subtest("one leaves through the gateway, the other one beside it as before"):
        leaves_as(mail, GATE)
        assert seen(web, 26) == HOME
        leaving = api("GET", "/cloud")["leaving"]
        assert leaving == [{"vm": mail["id"], "through": gateway, "problem": None}], leaving

    with subtest("the networks of both hosts stay out of reach, and so does the gateway beyond what everybody has"):
        far.succeed("nc -z -w 2 127.0.0.1 26")
        assert home.succeed(f"nc -w 4 {FAR_INSIDE} 26 < /dev/null").strip(), "the host itself gets there"
        assert seen(mail, 26, FAR_INSIDE) == "", "its network lets it out to the internet only"
        gate.fail(at(mail, "true"))
        home.fail(at(mail, "nc -z -w 3 ${address.gate} 18110"))

    with subtest("from outside: the port says who connects, and the name leads there"):
        assert far.succeed(f"echo hello | nc -w 5 {GATE} 25").strip() == "heard"
        said = home.succeed(at(mail, "cat /run/said-25")).split()
        assert said[:3] == ["PROXY", "TCP4", FAR], said
        api("POST", "/records", {"name": "example.org", "data": {"type": "MX", "preference": 10, "server": "mail.example.org"}})
        api("POST", "/records", {"name": "example.org", "data": {"type": "TXT", "text": "v=spf1 mx -all"}})
        api("POST", "/records", {"name": "kernoid1._domainkey.example.org", "data": {"type": "TXT", "text": "v=DKIM1; k=rsa; p=" + "A" * 392}})
        far.wait_until_succeeds(f"dig +short @{GATE} example.org MX | grep -qx '10 mail.example.org.'", timeout=60)
        assert far.succeed(f"dig +short @{GATE} mail.example.org A").strip() == GATE
        assert far.succeed(f"dig +short @{GATE} example.org TXT").strip() == '"v=spf1 mx -all"'
        assert far.succeed(f"dig +short +tcp @{GATE} kernoid1._domainkey.example.org TXT").count("A") == 392

    def certificate():
        text = f"openssl s_client -connect {GATE}:465 -servername mail.example.org < /dev/null 2>/dev/null"
        issuer = far.succeed(f"{text} | openssl x509 -noout -issuer -serial").strip()
        return issuer, far.succeed(f"{text} | openssl x509 -noout -pubkey")

    with subtest("it gets its own certificate behind the gateway, which has the port the authority asks at"):
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"mail.example.org\"'")
        home.wait_until_succeeds(at(mail, "systemctl start acme-order-renew-mail.example.org && grep -q BEGIN /var/lib/acme/mail.example.org/key.pem"), timeout=240)
        home.succeed(at(mail, "systemctl restart tls"))
        home.wait_until_succeeds(at(mail, "nc -z 127.0.0.1 465"), timeout=30)
        first = certificate()
        assert "Pebble" in first[0], first
        # One after the other: together, it might still read the old one.
        home.succeed(at(mail, "systemctl restart acme-order-renew-mail.example.org && systemctl restart tls"))
        home.wait_until_succeeds(at(mail, "nc -z 127.0.0.1 465"), timeout=30)
        second = certificate()
        assert first[0] != second[0], "a new certificate"
        assert first[1] == second[1], "of the same key"

    # From here on it says something all the time: whoever listens there must never see the address at home.
    far.succeed("rm -f /run/sees-26; systemctl restart sees-26")
    home.succeed(at(mail, f"systemd-run --unit talks --setenv=PATH=$PATH sh -c 'while true; do nc -w 1 {FAR} 26 < /dev/null; sleep 0.2; done'"))
    far.wait_until_succeeds("test -s /run/sees-26", timeout=30)

    with subtest("whatever is started anew at home, it does not leave from there"):
        for unit in ["systemd-networkd", "uflosc-link", "uflosc-guard", "uflosc-host", "uflosc"]:
            home.succeed(f"systemctl restart {unit}")
            time.sleep(3)
            leaves_as(mail, GATE, seconds=60)
        home.succeed("ip link del uflosc-wg")
        time.sleep(5)
        assert seen(mail) == ""
        home.succeed("systemctl restart uflosc-link")
        leaves_as(mail, GATE)

    with subtest("while the gateway is away nothing gets out, and then it does again"):
        gate.shutdown()
        assert seen(mail) == ""
        assert seen(web) == HOME, "the other one does not mind"
        gate.start()
        gate.wait_for_unit("uflosc-link.service")
        leaves_as(mail, GATE, seconds=120)

    with subtest("after its host started anew, too"):
        home.shutdown()
        home.start()
        home.wait_for_unit("uflosc-link.service")
        home.wait_until_succeeds(at(mail, "true"), timeout=240)
        leaves_as(mail, GATE, seconds=120)
        home.succeed(at(mail, f"systemd-run --unit talks --setenv=PATH=$PATH sh -c 'while true; do nc -w 1 {FAR} 26 < /dev/null; sleep 0.2; done' || true"))

    with subtest("the gateway gets in as itself only, not as somebody on the internet or another machine"):
        gate.succeed(f"curl -s -o /dev/null -m 5 --http0.9 http://{address(mail)}:25/ || test $? = 28")
        for other in ["8.8.4.4", address(web)]:
            gate.succeed(f"ip address add {other}/32 dev lo")
            gate.fail(f"nc -z -w 3 -s {other} {address(mail)} 25")
            gate.fail(f"nc -z -w 3 -s {other} {address(mail)} 22")
            gate.succeed(f"ip address del {other}/32 dev lo")

    with subtest("a network that lets nothing out does not let it out through the gateway either"):
        plan = {"name": "inside", "cidr": inside["cidr"]}
        api("PUT", f"/networks/{inside['id']}", {**plan, "outside": "nothing"})
        retry(lambda _: seen(mail) == "", timeout_seconds=60)
        api("PUT", f"/networks/{inside['id']}", {**plan, "outside": "internet"})
        leaves_as(mail, GATE)

    with subtest("whoever does not know of it does not take it back, and taken back it leaves from home"):
        addresses = set(far.succeed("cat /run/sees-26").split())
        assert addresses == {GATE}, addresses
        unknowing = {name: value for name, value in server.items() if name != "leaves_through"}
        assert api("PUT", f"/vms/{mail['id']}", unknowing)["leaves_through"] == gateway
        assert "leaves_through = \"gate\"" in home.succeed("uflosc describe")
        api("PUT", f"/vms/{mail['id']}", {**server, "leaves_through": None})
        leaves_as(mail, HOME)
        assert home.succeed("ip -4 rule show priority 5182").strip() == ""
        home.fail("wg show uflosc-wg allowed-ips | grep -F 0.0.0.0/0")
  '';
}
