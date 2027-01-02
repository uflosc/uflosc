# SPDX-License-Identifier: AGPL-3.0-or-later
# The way in for devices of people: a laptop links itself to a gateway and finds the designer under a name nobody outside has
# an address for, with a certificate made over DNS by an authority beside the cloud, and logs in with a kernoid. It gets
# nowhere else until a rule says so, asks the cloud for the cloud's names only, and is out once it is revoked.
{ self, kernoid, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  password = "a password for this test only";
  # The authority's own web server needs a certificate as well: made here, for this test only.
  acme = pkgs.runCommand "acme-test" { nativeBuildInputs = [ pkgs.openssl ]; } ''
    mkdir $out
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 36500 -subj "/CN=acme.test" \
      -addext "subjectAltName=DNS:acme.test" -keyout $out/key.pem -out $out/cert.pem
  '';
  pebble = pkgs.writers.writeJSON "pebble.json" {
    pebble = {
      listenAddress = "0.0.0.0:14000";
      managementListenAddress = "0.0.0.0:15000";
      certificate = "${acme}/cert.pem";
      privateKey = "${acme}/key.pem";
      httpPort = 80;
      tlsPort = 443;
      ocspResponderURL = "";
      externalAccountBindingRequired = false;
    };
  };
  # A person's browser on the laptop: `visit ADDRESS`.
  visit = pkgs.writers.writePython3Bin "visit" { doCheck = false; } ''
    import json
    import ssl
    import sys
    from http.cookiejar import CookieJar
    from urllib.error import HTTPError
    from urllib.parse import parse_qs, urlsplit
    from urllib.request import HTTPCookieProcessor, HTTPRedirectHandler, HTTPSHandler, Request, build_opener

    HERE, THERE = sys.argv[2], "http://login.kernoid.test:8080"


    class Stay(HTTPRedirectHandler):
        def redirect_request(self, *_):
            return None


    jar = CookieJar()
    trusted = HTTPSHandler(context=ssl.create_default_context(cafile="/root/roots.pem"))
    browser = build_opener(HTTPCookieProcessor(jar), trusted, Stay)


    def ask(method, url, body=None, **headers):
        headers = {name.replace("_", "-"): value for name, value in headers.items()}
        data = None
        if body is not None:
            data, headers["content-type"] = json.dumps(body).encode(), "application/json"
        try:
            answer = browser.open(Request(url, data, headers, method=method))
        except HTTPError as error:
            answer = error
        text = answer.read()
        return answer.status, answer.headers.get("location"), json.loads(text) if text[:1] == b"{" else text


    def expect(wanted, answer):
        assert answer[0] == wanted, answer
        return answer


    authorize = expect(303, ask("GET", f"{HERE}/auth/login"))[1]
    page = expect(303, ask("GET", authorize))[1]
    request = parse_qs(urlsplit(page).query)["authRequest"][0]
    session = expect(201, ask("POST", f"{THERE}/v1/sessions", {"address": sys.argv[1], "password": "${password}"}))[2]
    done = ask("POST", f"{THERE}/v1/auth-requests/{request}", {"confirmed": True}, authorization=f"Bearer {session['token']}")
    expect(303, ask("GET", expect(200, done)[2]["callback_url"]))
    secure = all(cookie.secure for cookie in jar if "kernoid-auth" in cookie.name)
    role = expect(200, ask("GET", f"{HERE}/api/v1/cloud"))[2]["me"]["role"]
    made = ask("POST", f"{HERE}/api/v1/networks", {"name": sys.argv[3]}, kernoid_csrf="1", origin=HERE)[0]
    print(json.dumps([role, made, secure]))
  '';
  # One connection that asks again every second, and ends with it: `stays ADDRESS`.
  stays = pkgs.writers.writePython3Bin "stays" { doCheck = false; } ''
    import sys
    import time
    from http.client import HTTPConnection

    line = HTTPConnection(sys.argv[1], 80, timeout=5)
    line.connect()
    line.auto_open = 0
    while True:
        line.request("GET", "/")
        print(line.getresponse().read().decode().strip(), flush=True)
        time.sleep(1)
  '';
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
in
{
  name = "uflosc-vpn";

  # Everything that is somewhere else: who logs people in, who makes certificates, and a resolver of names.
  nodes.world = { nodes, ... }: {
    imports = [ kernoid.nixosModules.kernoid ];
    virtualisation = { memorySize = 2048; diskSize = 4096; vlans = [ 1 2 ]; };
    environment.systemPackages = [ pkgs.dig ];
    environment.etc."kernoid/secrets.env" = {
      mode = "0400";
      text = "KERNOID__ENCRYPTION__MAIN_KEY=000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    };
    services.kernoid = {
      enable = true;
      environmentFiles = [ "/etc/kernoid/secrets.env" ];
      openFirewall = true;
      settings = {
        outbound.allow_private_networks = true;
        services = { mail = false; calendars = false; files = false; relay = false; notifications = false; };
        blob.kind = "database";
        http = { listen = "0.0.0.0:8080"; public_scheme = "http"; public_port = 8080; };
      };
    };
    networking.firewall = { allowedTCPPorts = [ 53 14000 15000 ]; allowedUDPPorts = [ 53 ]; };
    services.resolved.enable = false;
    services.unbound = {
      enable = true;
      resolveLocalQueries = false;
      enableRootTrustAnchor = false;
      settings = {
        server = {
          interface = [ "0.0.0.0" ];
          access-control = [ "0.0.0.0/0 allow" ];
          do-ip6 = false;
          local-zone = [ "\"elsewhere.test.\" static" ];
          local-data = [ "\"www.elsewhere.test. A 203.0.113.9\"" ];
          log-queries = true;
        };
        stub-zone = [ { name = "example.org"; stub-addr = nodes.gate.networking.primaryIPAddress; stub-no-cache = true; } ];
      };
    };
    systemd.services.pebble = {
      wantedBy = [ "multi-user.target" ];
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      environment = { PEBBLE_VA_NOSLEEP = "1"; PEBBLE_WFE_NONCEREJECT = "0"; };
      serviceConfig.ExecStart = "${pkgs.lib.getExe' pkgs.pebble "pebble"} -config ${pebble} -dnsserver 127.0.0.1:53";
    };
  };

  nodes.gate = {
    imports = [ common ];
    virtualisation.vlans = [ 1 2 ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
    services.openssh.enable = true;
  };

  nodes.home = { nodes, ... }: {
    imports = [ common ];
    virtualisation = { cores = 4; memorySize = 3072; diskSize = 12288; vlans = [ 1 ]; qemu.options = [ "-cpu host" ]; };
    services.openssh.enable = true;
    services.resolved.enable = false;
    networking.resolvconf.enable = false;
    environment.etc."resolv.conf".text = "nameserver ${nodes.world.networking.primaryIPAddress}\n";
    networking.hosts.${nodes.world.networking.primaryIPAddress} = [ "login.kernoid.test" "acme.test" ];
    uflosc.ways.authority = "https://acme.test:14000/dir";
    systemd.services.uflosc-certificate.environment.LEGO_CA_CERTIFICATES = "${acme}/cert.pem";
    uflosc.hypervisor = {
      enable = true;
      images."test.nixos.page" = self.lib.guest system [
        ({ pkgs, ... }: {
          networking.firewall.allowedTCPPorts = [ 80 81 ];
          environment.systemPackages = [ pkgs.curl ];
          systemd.services = pkgs.lib.genAttrs [ "page-80" "page-81" ] (name: {
            wantedBy = [ "multi-user.target" ];
            script = "mkdir -p /run/${name}; echo a page > /run/${name}/index.html; exec ${pkgs.lib.getExe pkgs.darkhttpd} /run/${name} --port ${pkgs.lib.removePrefix "page-" name}";
          });
        })
      ];
      login = {
        issuer = "http://login.kernoid.test:8080";
        clientId = "THE-CLIENT-ID";
        clientSecretFile = "/var/lib/secrets/uflosc";
        url = "https://cloud.example.org";
        allowPrivate = true;
      };
    };
  };

  # It reaches the gateway and the world, and not the host of the designer.
  nodes.laptop = { nodes, ... }: {
    virtualisation.vlans = [ 2 ];
    networking.useNetworkd = true;
    services.resolved.enable = true;
    networking.nameservers = [ (pkgs.lib.head nodes.world.networking.interfaces.eth2.ipv4.addresses).address ];
    networking.hosts.${(pkgs.lib.head nodes.world.networking.interfaces.eth2.ipv4.addresses).address} = [ "login.kernoid.test" ];
    networking.firewall.checkReversePath = "loose";
    networking.interfaces.eth1.ipv4.routes = [
      { address = nodes.gate.networking.primaryIPAddress; prefixLength = 32; via = (pkgs.lib.head nodes.gate.networking.interfaces.eth2.ipv4.addresses).address; }
    ];
    environment.systemPackages = [ pkgs.wireguard-tools pkgs.dig stays visit ];
  };
  # Another device of the same cloud.
  nodes.phone = { nodes, ... }: {
    virtualisation.vlans = [ 2 ];
    networking.useNetworkd = true;
    services.resolved.enable = false;
    networking.firewall.checkReversePath = "loose";
    networking.interfaces.eth1.ipv4.routes = [
      { address = nodes.gate.networking.primaryIPAddress; prefixLength = 32; via = (pkgs.lib.head nodes.gate.networking.interfaces.eth2.ipv4.addresses).address; }
    ];
    environment.systemPackages = [ pkgs.wireguard-tools pkgs.dig ];
  };

  testScript = { nodes, ... }: ''
    import json
    import re
    import time

    API = "http://127.0.0.1:18110/api/v1"
    GATE = "${nodes.gate.networking.primaryIPAddress}"
    WORLD = "${nodes.world.networking.primaryIPAddress}"
    NAME = "cloud.example.org"

    start_all()
    for node in [world, gate, home, laptop, phone]:
        node.wait_for_unit("multi-user.target")

    with subtest("a kernoid with the application, which knows both addresses of the designer"):
        world.wait_for_unit("kernoid.service")
        world.wait_for_open_port(8080)

        def admin(command):
            return world.succeed(f"kernoid-admin {command}").strip()

        admin("instance add --name Test --domain login.kernoid.test")
        tenant = admin(f"tenant add {admin('instance list').split()[0]} --name Test").split()[-1]
        admin(f"tenant add-domain {tenant} example.test")
        admin(f"tenant verify-domain {tenant} example.test --trust")
        people = {}
        for name in ["root", "ada"]:
            people[name] = admin(f"account add {tenant} {name}@example.test --name {name}").split()[-1]
            world.succeed(f"echo '${password}' | kernoid-admin account password {people[name]}")
        admin(f"tenant grant {tenant} --account {people['root']} --role tenant_admin")
        project = admin(f"project add {tenant} --name uflosc").split()[-1]
        app = admin(f"app add {project} --name uflosc --redirect-uri https://{NAME}/auth/callback --redirect-uri http://127.0.0.1:18110/auth/callback")
        client = re.findall(r"client_id: +(\S+)", app)[0]
        secret = re.findall(r"^secret: +(\S+)", app, re.M)[0]
        people["robot"] = admin(f"account add-service {tenant} --name robot").split()[-1]
        robot = re.findall(r"kss1\.\S+", admin(f"account service-secret add {people['robot']}"))[0]

        def ask(method, path, body, token=None):
            bearer = f"-H 'authorization: Bearer {token}'" if token else ""
            said = world.succeed(f"curl -sS --fail-with-body -X {method} -H 'host: login.kernoid.test' -H 'content-type: application/json' {bearer} -d '{json.dumps(body)}' http://127.0.0.1:8080/v1{path}")
            return json.loads(said) if said else None

        token = ask("POST", "/sessions", {"address": "root@example.test", "password": "${password}"})["token"]
        ask("PUT", f"/projects/{project}/roles/admin", {"display_name": "admin"}, token)
        for name in ["ada", "robot"]:
            ask("PUT", f"/projects/{project}/authorizations/admin/account/{people[name]}", {}, token)
        config = home.succeed("systemctl cat uflosc | grep -oE '/nix/store/[^ ]*uflosc.toml'").strip()
        home.succeed("mkdir -p /var/lib/secrets", f"sed 's/THE-CLIENT-ID/{client}/' {config} > /root/uflosc.toml",
            f"mount --bind /root/uflosc.toml {config}", f"(umask 077; echo '{secret}' > /var/lib/secrets/uflosc; echo '{robot}' > /root/robot; tr -d '\\n' < /root/robot > /root/robot-bare)",
            "systemctl reset-failed uflosc", "systemctl restart uflosc")
        home.wait_for_open_port(18110)
        endpoint = json.loads(home.succeed("curl -s http://login.kernoid.test:8080/.well-known/openid-configuration"))["token_endpoint"]

    ROBOT = f"UFLOSC_ALLOW_HTTP=1 UFLOSC_ISSUER=http://login.kernoid.test:8080 UFLOSC_PROJECT={project} UFLOSC_SERVICE_ACCOUNT={people['robot']} UFLOSC_SERVICE_SECRET_FILE=/root/robot"

    def sign_in():
        form = f"-d grant_type=client_credentials -d client_id={people['robot']} --data-urlencode client_secret@/root/robot-bare --data-urlencode scope=urn:kernoid:project:id:{project}"
        said = home.succeed(f"curl -sS --fail-with-body {form} {endpoint}")
        home.succeed(f"(umask 077; echo '{json.loads(said)['access_token']}' > /root/token)")

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H \"authorization: Bearer $(cat /root/token)\" -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    with subtest("the gateway answers for the zone and joins"):
        sign_in()
        retry(lambda _: api("GET", "/cloud")["home"] is not None, timeout_seconds=60)
        retry(lambda _: any((host.get("link") or {}).get("key") for host in api("GET", "/cloud")["hosts"]), timeout_seconds=60)
        gate.wait_for_unit("uflosc-link.service")
        gateway = api("POST", "/hosts", {"name": "gate", "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "driver": "gateway", "endpoint": f"{GATE}:51820", "link_key": gate.succeed("uflosc-host key").strip(), "zones": ["example.org"]})["id"]
        invite = api("POST", "/invites", {"host": gateway})["invite"]
        gate.succeed(f"echo '{invite}' | uflosc-join")
        gate.wait_for_unit("uflosc-host.service")
        here = api("GET", "/cloud")["home"]
        world.wait_until_succeeds(f"dig +short @{GATE} example.org SOA | grep .", timeout=90)
        network = api("POST", "/networks", {"name": "inside"})["id"]
        vm = api("POST", "/vms", {"name": "page", "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}", "cpus": 1,
            "memory_mib": 512, "disk_gib": 3, "host": here, "recipe": "test.nixos.page", "networks": [network], "ssh_keys": []})
        machine = vm["interfaces"][0]["address"]
        api("PUT", f"/vms/{vm['id']}/power", {"on": True})

    with subtest("the designer gets a certificate over DNS, for a name nobody outside has an address for"):
        home.succeed(f"{ROBOT} uflosc vpn {NAME} --host gate | grep 'https://{NAME} for devices, through host.gate'")
        def certified(_):
            vpn = api("GET", "/cloud")["vpn"]
            return vpn["lacks"] is None and vpn["certificate"] is not None and "Pebble" in vpn["certificate"]["issuer"]
        try:
            retry(certified, timeout_seconds=240)
        except Exception:
            print(api("GET", "/cloud")["vpn"], home.execute("journalctl -o cat -u uflosc-certificate -u uflosc-ways | tail -n 60")[1])
            raise
        for server in [GATE, WORLD]:
            assert "NXDOMAIN" in world.succeed(f"dig @{server} {NAME} A"), server
        # What the authority wanted to read is gone again.
        world.wait_until_succeeds(f"dig @{GATE} _acme-challenge.{NAME} TXT | grep NXDOMAIN", timeout=60)
        home.fail("sudo -u uflosc-host ls /var/lib/uflosc-designer")
        world.succeed("curl -sk https://127.0.0.1:15000/roots/0 > /root/roots.pem")
        laptop.succeed(f"echo '{world.succeed('base64 -w0 /root/roots.pem').strip()}' | base64 -d > /root/roots.pem")

    def enroll(name, node, file="/root/uflosc.conf"):
        home.succeed(f"rm -f {file}; {ROBOT} uflosc enroll {name} --system linux --file {file}", f"test $(stat -c %a {file}) = 600")
        node.succeed(f"(umask 077; echo '{home.succeed(f'base64 -w0 {file}').strip()}' | base64 -d > {file})")
        return [device for device in api("GET", "/cloud")["devices"] if device["name"] == name][0]

    PAGE = f"curl -sS -m 5 --cacert /root/roots.pem https://{NAME}"

    def code(path="/", more=""):
        return f"{PAGE}{path} -o /dev/null -w '%{{http_code}}' {more}"

    with subtest("a laptop links itself and finds it"):
        laptop.fail(f"resolvectl query {NAME}", f"curl -m 3 -k --resolve {NAME}:443:10.202.0.2 https://{NAME}/")
        mac = enroll("MacBook", laptop)
        # The private key is in that file and nowhere else.
        private = re.findall(r"PrivateKey = (\S+)", laptop.succeed("cat /root/uflosc.conf"))[0]
        home.fail(f"grep -rF '{private}' /var/lib/uflosc /var/lib/uflosc-networks /var/lib/uflosc-link")
        laptop.succeed("wg-quick up /root/uflosc.conf")
        laptop.wait_until_succeeds(f"resolvectl query {NAME} | grep 10.202.0.2", timeout=60)
        assert laptop.wait_until_succeeds(code(), timeout=60) == "200"
        assert laptop.succeed(code("/api/v1/cloud")) == "401"
        assert laptop.succeed(f"curl -s -m 5 -o /dev/null -w '%{{http_code}} %{{redirect_url}}' http://{NAME}/x") == f"308 https://{NAME}/x"
        # Under another name there is nothing.
        laptop.fail("curl -sk -m 5 --resolve other.example.org:443:10.202.0.2 https://other.example.org/")

    with subtest("a person logs in there, and over SSH at the computer itself as before"):
        assert json.loads(laptop.succeed(f"visit ada@example.test https://{NAME} ada")) == ["admin", 201, True]
        authorize = home.succeed("curl -s -o /dev/null -w '%{redirect_url}' http://127.0.0.1:18110/auth/login")
        assert "redirect_uri=http%3A%2F%2F127.0.0.1%3A18110%2Fauth%2Fcallback" in authorize, authorize

    with subtest("the laptop asks the cloud for its names only"):
        laptop.succeed("resolvectl query www.elsewhere.test | grep 203.0.113.9")
        world.succeed("journalctl -u unbound | grep www.elsewhere.test")
        laptop.fail(f"resolvectl --interface=uflosc domain | grep -v '~{NAME}'")
        world.fail(f"journalctl -u unbound | grep '${(pkgs.lib.head nodes.laptop.networking.interfaces.eth1.ipv4.addresses).address} {NAME}. A' | tail -n +3 | grep .")

    def everywhere(node):
        # Whoever has the device can write any route into it.
        node.succeed("ip route replace 10.0.0.0/8 dev uflosc", "wg set uflosc peer $(wg show uflosc peers) allowed-ips 10.0.0.0/8")

    def closed(node, address, port):
        node.fail(f"timeout 4 bash -c '</dev/tcp/{address}/{port}'")

    links = [host["link"]["address"] for host in api("GET", "/cloud")["hosts"]]

    with subtest("and gets nowhere else"):
        home.wait_until_succeeds(f"curl -s -m 3 http://{machine}:80/ | grep 'a page'", timeout=300)
        phone_is = enroll("phone", phone)
        phone.succeed("sed -i /PostUp/d /root/uflosc.conf", "wg-quick up /root/uflosc.conf")
        phone.wait_until_succeeds(f"dig +short +time=2 +tries=1 @10.202.0.1 {NAME} | grep 10.202.0.2", timeout=60)
        everywhere(laptop)
        assert laptop.succeed(code()) == "200"
        for address in ["10.202.0.1", "10.202.0.2", "10.200.0.1", *links]:
            for port in [22, 18110, 18111, 18112]:
                closed(laptop, address, port)
            laptop.fail(f"ping -c 1 -W 2 {address}")
        for port in [22, 80, 81]:
            closed(laptop, machine, port)
        for address in [machine, phone_is["address"]]:
            laptop.fail(f"ping -c 2 -W 2 {address}")
        phone.fail(f"ping -c 2 -W 2 {mac['address']}")

    with subtest("nobody but devices gets to the designer there, and nobody to a device"):
        for node in [gate, world]:
            closed(node, "10.202.0.2", 443)
        laptop.succeed("wg-quick down /root/uflosc.conf", "ip route add 10.202.0.0/24 via ${(pkgs.lib.head nodes.gate.networking.interfaces.eth2.ipv4.addresses).address}")
        closed(laptop, "10.202.0.2", 443)
        laptop.fail("dig +time=2 +tries=1 @10.202.0.1 example.org SOA")
        laptop.succeed("ip route del 10.202.0.0/24", "wg-quick up /root/uflosc.conf")
        assert laptop.wait_until_succeeds(code(), timeout=60) == "200"
        for node in [gate, home]:
            node.fail(f"ping -c 2 -W 2 {mac['address']}")

    with subtest("a rule lets it to one port of one machine"):
        api("POST", "/rules", {"from": {"kind": "device", "id": mac["id"]}, "to": {"kind": "vm", "id": vm["id"]}, "services": [{"kind": "tcp", "from": 80, "to": 80}], "note": ""})
        setup = api("GET", f"/devices/{mac['id']}/setup")["systems"][2]["configuration"]
        assert f"AllowedIPs = 10.202.0.1/32, 10.202.0.2/32, {machine}/32" in setup, setup
        everywhere(laptop)
        laptop.wait_until_succeeds(f"curl -s -m 3 http://{machine}:80/ | grep 'a page'", timeout=60)
        closed(laptop, machine, 81)
        everywhere(phone)
        closed(phone, machine, 80)

    with subtest("after a restart it is all there again"):
        for node in [gate, home]:
            node.shutdown()
        for node in [gate, home]:
            node.start()
        home.wait_for_unit("multi-user.target")
        # The configuration with the id of the application was only put over the other.
        home.succeed(f"mount --bind /root/uflosc.toml {config}", "systemctl restart uflosc")
        home.wait_for_open_port(18110)
        assert laptop.wait_until_succeeds(code(), timeout=120) == "200"
        sign_in()

    with subtest("a device that is lost is out, also in the middle of something"):
        # A device that was quiet notices only after a while that the gateway has started again: WireGuard waits 15 seconds for an answer.
        phone.wait_until_succeeds(f"dig +short +time=2 +tries=1 @10.202.0.1 {NAME} | grep 10.202.0.2", timeout=60)
        # The machine inside starts again as well.
        laptop.wait_until_succeeds(f"curl -s -m 3 http://{machine}:80/ | grep 'a page'", timeout=300)
        laptop.succeed(f"systemd-run --unit=stays stays {machine}")
        laptop.wait_until_succeeds("test $(journalctl -o cat -u stays | grep -c 'a page') -ge 5", timeout=30)
        gate.succeed(f"wg show uflosc-wg allowed-ips | grep {mac['address']}/32")
        began = time.time()
        home.succeed(f"{ROBOT} uflosc revoke MacBook")
        laptop.wait_until_fails(code(), timeout=40)
        print(f"out after {time.time() - began:.0f} seconds")
        # The host of the designer may hear of it before the gateway does.
        gate.wait_until_fails(f"wg show uflosc-wg allowed-ips | grep {mac['address']}/32", timeout=40)
        print(f"the gateway let go of it after {time.time() - began:.0f} seconds")
        # The others stay in, without a pause.
        phone.succeed(f"dig +short +time=2 +tries=1 @10.202.0.1 {NAME} | grep 10.202.0.2")
        laptop.wait_until_fails("systemctl is-active stays", timeout=20)
        laptop.succeed("journalctl -o cat -u stays | grep -i 'timed out'")
        closed(laptop, machine, 80)
        retry(lambda _: api("GET", "/cloud")["vpn"]["still_in"] == [], timeout_seconds=40)
        cloud = api("GET", "/cloud")
        assert [device["name"] for device in cloud["devices"]] == ["phone"] and cloud["rules"] == []
  '';
}
