# SPDX-License-Identifier: AGPL-3.0-or-later
# A hypervisor whose designer wants a login, and a running kernoid as the provider: the host still joins its own cloud,
# nobody gets in without a login, and the roles in kernoid's project say who may do what – in the browser, at a command line
# and for a service account. Then the console of a machine without a network: who may open it, and how long.
{ self, kernoid, pkgs }:

let
  password = "a password for this test only";
  # The browser of somebody who logs in: walks the login as a browser and kernoid's login page do.
  walk = ''
    import json
    import sys
    from http.cookiejar import CookieJar
    from urllib.error import HTTPError
    from urllib.parse import parse_qs, urlsplit
    from urllib.request import HTTPCookieProcessor, HTTPRedirectHandler, Request, build_opener

    HERE, THERE = "http://127.0.0.1:18110", "http://login.kernoid.test:8080"


    class Stay(HTTPRedirectHandler):
        def redirect_request(self, *_):
            return None


    jar = CookieJar()
    browser = build_opener(HTTPCookieProcessor(jar), Stay)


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
        try:
            said = json.loads(text)
        except ValueError:
            said = text.decode(errors="replace")
        return answer.status, answer.headers.get("location"), said


    def expect(wanted, answer):
        assert answer[0] == wanted, answer
        return answer


    authorize = expect(303, ask("GET", f"{HERE}/auth/login"))[1]
    page = expect(303, ask("GET", authorize))[1]
    request = parse_qs(urlsplit(page).query)["authRequest"][0]
    session = expect(201, ask("POST", f"{THERE}/v1/sessions", {"address": sys.argv[1], "password": "${password}"}))[2]
    # The person confirms the login: kernoid asks for that where the application is on their own computer.
    done = ask("POST", f"{THERE}/v1/auth-requests/{request}", {"confirmed": True}, authorization=f"Bearer {session['token']}")
    expect(303, ask("GET", expect(200, done)[2]["callback_url"]))
    assert any(cookie.name == "kernoid-auth" and cookie.has_nonstandard_attr("HttpOnly") for cookie in jar), jar
  '';
  # `browse ADDRESS` says what this person sees and may change.
  browse = pkgs.writers.writePython3Bin "browse" { doCheck = false; } (walk + ''
    sees, _, cloud = ask("GET", f"{HERE}/api/v1/cloud")
    forged = ask("POST", f"{HERE}/api/v1/networks", {"name": "forged"})[0]
    network = ask("POST", f"{HERE}/api/v1/networks", {"name": sys.argv[1].split("@")[0]}, kernoid_csrf="1")[0]
    invite = ask("POST", f"{HERE}/api/v1/invites", {}, kernoid_csrf="1")[0]
    leave = expect(200, ask("POST", f"{HERE}/auth/logout", kernoid_csrf="1"))[2]["next"]
    # The provider ends its own login as well, and leads back.
    back = ask("GET", leave)
    assert back[0] in (302, 303) and back[1] == f"{HERE}/", back
    after = ask("GET", f"{HERE}/api/v1/cloud")[0]
    print(json.dumps({"sees": sees, "forged": forged, "network": network, "invite": invite, "after": after,
                      "cloud": cloud if sees == 200 else None}))
  '');
  # A terminal at the WebSocket of a console.
  terminal = ''
    import json
    import time
    from websockets.exceptions import ConnectionClosed, InvalidStatus
    from websockets.sync.client import connect


    def line_to(vm, ticket, origin, **headers):
        return connect(f"ws://127.0.0.1:18110/api/v1/vms/{vm}/console/stream?ticket={ticket}", origin=origin,
                       additional_headers=headers, compression=None)


    # What came after the last thing waited for: it may come in one piece with it.
    rest = [b""]


    def until(line, wanted, press=False):
        seen, end = rest[0], time.time() + 90
        while wanted not in seen:
            assert time.time() < end, seen
            try:
                seen += line.recv(timeout=3)
            except TimeoutError:
                if press:
                    line.send(b"\r")
        rest[0] = seen.partition(wanted)[2]


    def why(line):
        try:
            while True:
                line.recv(timeout=60)
        except ConnectionClosed as closed:
            return closed.rcvd.code, closed.rcvd.reason


  '';
  websockets = { doCheck = false; libraries = [ pkgs.python3Packages.websockets ]; };
  # `console ADDRESS MACHINE HOW` opens one as this person.
  console = pkgs.writers.writePython3Bin "console" websockets (terminal + walk + ''

    vm, how = sys.argv[2:]
    sent = "; ".join(f"{cookie.name}={cookie.value}" for cookie in jar)


    def ticket():
        return ask("POST", f"{HERE}/api/v1/vms/{vm}/console", kernoid_csrf="1")


    def opens(ticket, origin=HERE, vm=vm):
        return line_to(vm, ticket, origin, Cookie=sent)


    def refused(*args):
        try:
            opens(*args).close()
            return 101
        except InvalidStatus as error:
            return error.response.status_code


    status, _, said = ticket()
    if how == "ask" or status != 200:
        print(json.dumps([status, said.get("error")]))
        sys.exit()
    if how == "refused":
        time.sleep(31)
        fresh = ticket()[2]["ticket"]
        print(json.dumps([refused(said["ticket"]), refused("x"), refused(fresh, "https://evil.example"), refused(fresh)]))
        sys.exit()
    with opens(said["ticket"]) as line:
        until(line, b"root@mute:~]#", press=True)
        if how == "talk":
            line.send(b"ip -br address; echo here-$((40 + 2)) $(id -un)\r")
            until(line, b"here-42 root")
            # The way in is this line alone: SSH still wants a key, and no other terminal is logged in.
            line.send(b"ssh -o StrictHostKeyChecking=no -o BatchMode=yes root@127.0.0.1 true; echo ssh-$?\r")
            until(line, b"Permission denied (publickey)")
            until(line, b"ssh-255")
            line.send(b"echo others=$(systemctl cat 'getty@tty1' 'serial-getty@ttyS1' | grep -c autologin) $(id -un)\r")
            until(line, b"others=0 ")
            # Logged out, there is a new one.
            line.send(b"exit\r")
            until(line, b"automatic login")
            until(line, b"root@mute:~]#")
            print(json.dumps([refused(said["ticket"]), ticket()[0]]))
        elif how == "logout":
            expect(200, ask("POST", f"{HERE}/auth/logout", kernoid_csrf="1"))
            print(json.dumps(why(line)))
        else:
            open("/run/open", "w").close()
            print(json.dumps(why(line)))
  '');
  # `robot-console TOKEN-FILE MACHINE`: the same for a program.
  robotConsole = pkgs.writers.writePython3Bin "robot-console" websockets (terminal + ''
    import sys
    from urllib.request import Request, urlopen

    bearer = f"Bearer {open(sys.argv[1]).read().strip()}"
    asked = Request(f"http://127.0.0.1:18110/api/v1/vms/{sys.argv[2]}/console", b"", {"authorization": bearer}, method="POST")
    with line_to(sys.argv[2], json.load(urlopen(asked))["ticket"], None, Authorization=bearer) as line:
        until(line, b"root@mute:~]#", press=True)
        open("/run/open", "w").close()
        print(json.dumps(why(line)))
  '');
in
{
  name = "uflosc-login";

  nodes.provider = { nodes, ... }: {
    imports = [ kernoid.nixosModules.kernoid ];
    virtualisation = { memorySize = 2048; diskSize = 4096; };
    networking.hosts.${nodes.cloud.networking.primaryIPAddress} = [ "uflosc.test" ];
    environment.etc."kernoid/secrets.env" = {
      mode = "0400";
      text = "KERNOID__ENCRYPTION__MAIN_KEY=000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    };
    services.kernoid = {
      enable = true;
      environmentFiles = [ "/etc/kernoid/secrets.env" ];
      openFirewall = true;
      settings = {
        # It tells uflosc when a login ends, which has a private address here.
        outbound.allow_private_networks = true;
        # Identity alone.
        services = { mail = false; calendars = false; files = false; relay = false; notifications = false; };
        blob.kind = "database";
        http = { listen = "0.0.0.0:8080"; public_scheme = "http"; public_port = 8080; };
      };
    };
  };

  nodes.cloud = { nodes, ... }: {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    networking.hosts.${nodes.provider.networking.primaryIPAddress} = [ "login.kernoid.test" ];
    virtualisation = { cores = 4; memorySize = 4096; diskSize = 12288; qemu.options = [ "-cpu host" ]; };
    environment.systemPackages = [ browse console robotConsole pkgs.jq ];
    # As a proxy before it does: kernoid gets to uflosc through this.
    networking.firewall.allowedTCPPorts = [ 18120 ];
    systemd.services.proxy = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${pkgs.lib.getExe pkgs.socat} TCP4-LISTEN:18120,reuseaddr,fork TCP4:127.0.0.1:18110";
    };
    uflosc.hypervisor = {
      enable = true;
      # Its network is broken: nothing leads into it but its console.
      images."test.nixos.mute" = self.lib.guest pkgs.stdenv.hostPlatform.system [
        ({ lib, ... }: {
          systemd.network.enable = lib.mkForce false;
          networking = { useNetworkd = lib.mkForce false; useDHCP = lib.mkForce false; };
        })
      ];
      login = {
        issuer = "http://login.kernoid.test:8080";
        clientId = "THE-CLIENT-ID";
        cliClientId = "THE-CLI-ID";
        afterLogout = "http://127.0.0.1:18110/";
        clientSecretFile = "/var/lib/secrets/uflosc";
        allowPrivate = true;
      };
    };
  };

  testScript = ''
    import json
    import re

    API = "http://127.0.0.1:18110/api/v1"
    start_all()

    with subtest("without the secret there is no management layer, rather than one without a login"):
        cloud.wait_for_unit("multi-user.target")
        cloud.fail(f"curl -s -m 3 {API}/cloud")

    with subtest("a project in kernoid, with the roles and the application"):
        provider.wait_for_unit("kernoid.service")
        provider.wait_for_open_port(8080)

        def admin(command):
            return provider.succeed(f"kernoid-admin {command}").strip()

        admin("instance add --name Test --domain login.kernoid.test")
        tenant = admin(f"tenant add {admin('instance list').split()[0]} --name Test").split()[-1]
        admin(f"tenant add-domain {tenant} example.test")
        admin(f"tenant verify-domain {tenant} example.test --trust")
        people = {}
        for name in ["root", "ada", "otto", "vera", "nobody"]:
            people[name] = admin(f"account add {tenant} {name}@example.test --name {name}").split()[-1]
            provider.succeed(f"echo '${password}' | kernoid-admin account password {people[name]}")
        admin(f"tenant grant {tenant} --account {people['root']} --role tenant_admin")
        project = admin(f"project add {tenant} --name uflosc").split()[-1]
        app = admin(f"app add {project} --name uflosc --redirect-uri http://127.0.0.1:18110/auth/callback --post-logout-redirect-uri http://127.0.0.1:18110/")
        client = re.findall(r"client_id: +(\S+)", app)[0]
        secret = re.findall(r"^secret: +(\S+)", app, re.M)[0]
        admin(f"app set-options {client} --backchannel-logout-uri http://uflosc.test:18120/auth/backchannel-logout")

        cli = re.findall(r"client_id: +(\S+)", admin(f"app add {project} --name cli --public --redirect-uri http://127.0.0.1/"))[0]
        admin(f"app set-options {cli} --jwt --offline-access")
        people["robot"] = admin(f"account add-service {tenant} --name robot").split()[-1]
        robot = re.findall(r"kss1\.\S+", admin(f"account service-secret add {people['robot']}"))[0]

        def ask(method, path, body, token=None):
            bearer = f"-H 'authorization: Bearer {token}'" if token else ""
            said = provider.succeed(f"curl -sS --fail-with-body -X {method} -H 'host: login.kernoid.test' -H 'content-type: application/json' {bearer} -d '{json.dumps(body)}' http://127.0.0.1:8080/v1{path}")
            return json.loads(said) if said else None

        token = ask("POST", "/sessions", {"address": "root@example.test", "password": "${password}"})["token"]
        for name, role in [("ada", "admin"), ("otto", "operator"), ("vera", "viewer"), ("robot", "viewer")]:
            ask("PUT", f"/projects/{project}/roles/{role}", {"display_name": role}, token)
            ask("PUT", f"/projects/{project}/authorizations/{role}/account/{people[name]}", {}, token)

    with subtest("with the login, this machine still joins its own cloud"):
        # kernoid chose the id only now; the configuration that names it is in the Nix store.
        config = cloud.succeed("systemctl cat uflosc | grep -oE '/nix/store/[^ ]*uflosc.toml'").strip()
        cloud.succeed("mkdir -p /var/lib/secrets", f"sed 's/THE-CLIENT-ID/{client}/; s/THE-CLI-ID/{cli}/' {config} > /run/uflosc.toml",
            f"mount --bind /run/uflosc.toml {config}", f"(umask 077; echo '{secret}' > /var/lib/secrets/uflosc)",
            "systemctl reset-failed uflosc", "systemctl restart uflosc")
        cloud.wait_for_open_port(18110)
        cloud.wait_until_succeeds("systemctl is-active uflosc-host && uflosc-host --state /var/lib/uflosc-host status | grep '^host '", timeout=60)
        assert cloud.succeed("stat -c '%U %a' /var/lib/uflosc/invite").strip() == "uflosc 600"
        cloud.succeed("sudo -u nobody true")
        cloud.fail(f"grep -F '{secret}' {config}", "sudo -u nobody cat /var/lib/secrets/uflosc")

    with subtest("nobody gets in without a login, not even on this machine"):
        for path in ["cloud", "history"]:
            assert cloud.succeed(f"curl -s -o /dev/null -w '%{{http_code}}' -H 'kernoid-csrf: 1' {API}/{path}") == "401"

    with subtest("the first login of all works at once"):
        # kernoid has not signed anything before, so its keys are new to everybody.
        cloud.succeed("browse vera@example.test")
        cloud.fail("journalctl -u uflosc | grep 'login failed'")

    with subtest("the roles of kernoid say who may do what"):
        for name, role, sees, network, invite in [("ada", "admin", 200, 201, 201), ("otto", "operator", 200, 201, 403), ("vera", "viewer", 200, 403, 403), ("nobody", None, 403, 403, 403)]:
            said = json.loads(cloud.succeed(f"browse {name}@example.test"))
            seen = said.pop("cloud")
            assert said == {"sees": sees, "forged": 403, "network": network, "invite": invite, "after": 401}, (name, said)
            if seen:
                assert (seen["me"]["name"], seen["me"]["role"], seen["me"]["login"]) == (name, role, True), seen["me"]
                assert (seen["me"]["email"], seen["me"]["account"]) == (f"{name}@example.test", people[name]), seen["me"]
                assert seen["me"]["account_url"] == "http://login.kernoid.test:8080/app/#/account", seen["me"]
                assert [host["name"] for host in seen["hosts"]] == ["cloud"], seen["hosts"]
                assert seen["home"] == seen["hosts"][0]["id"] == seen["host_agents"][0]["host"], seen

    UFLOSC = "XDG_STATE_HOME=/run/state UFLOSC_ALLOW_HTTP=1"
    KEPT = "/run/state/uflosc/logins.json"

    def sign_in(name):
        """Signs somebody in at the command line; they enter the code on another device, as kernoid's login page does."""
        cloud.succeed(f"rm -f /run/login; ({UFLOSC} uflosc login > /run/login 2>&1; echo \"ended $?\" >> /run/login) > /dev/null 2>&1 &")
        cloud.wait_until_succeeds("grep 'enter the code' /run/login", timeout=30)
        code = re.findall(r"enter the code (\S+)", cloud.succeed("cat /run/login"))[0]
        session = ask("POST", "/sessions", {"address": f"{name}@example.test", "password": "${password}"})["token"]
        request = ask("POST", "/device-requests", {"user_code": code}, session)["auth_request"]
        ask("POST", f"/auth-requests/{request}", {"consent": True}, session)
        cloud.wait_until_succeeds("grep '^ended' /run/login", timeout=60)
        return cloud.succeed("cat /run/login")

    with subtest("at a command line, a person signs in with a code"):
        assert "needs a login" in cloud.fail(f"{UFLOSC} uflosc describe 2>&1")
        cloud.succeed("printf 'uflosc = 1\\n[network.shell]\\n' > /run/cloud.toml")
        said = sign_in("vera")
        assert "as viewer" in said and "ended 0" in said, said
        cloud.succeed(f"{UFLOSC} uflosc describe", f"test $(stat -c %a {KEPT}) = 600")
        code = json.loads(cloud.execute(f"{UFLOSC} uflosc preview /run/cloud.toml --json")[1])["code"]
        assert "403" in cloud.fail(f"{UFLOSC} uflosc apply /run/cloud.toml --preview {code} 2>&1")
        said = sign_in("otto")
        assert "as operator" in said and "ended 0" in said, said
        cloud.succeed(f"{UFLOSC} uflosc apply /run/cloud.toml --preview {code}")
        assert "[network.shell]" in cloud.succeed(f"{UFLOSC} uflosc describe")

    with subtest("the login renews itself, until somebody signs out"):
        old = f"jq '.[].until = 0' {KEPT} > /run/old; cp /run/old {KEPT}"
        for _ in range(2):
            before = cloud.succeed(f"cat {KEPT}")
            cloud.succeed(old, f"{UFLOSC} uflosc describe")
            assert cloud.succeed(f"cat {KEPT}") != before
        cloud.succeed(f"cp {KEPT} /run/kept", f"{UFLOSC} uflosc logout")
        assert "needs a login" in cloud.fail(f"{UFLOSC} uflosc describe 2>&1")
        # A copy of it is worth nothing any more.
        cloud.succeed(f"cp /run/kept {KEPT}", old)
        assert "has ended" in cloud.fail(f"{UFLOSC} uflosc describe 2>&1")

    with subtest("a service account does what its role says"):
        cloud.succeed(f"(umask 077; echo '{robot}' > /run/robot)")
        ROBOT = f"{UFLOSC} UFLOSC_ISSUER=http://login.kernoid.test:8080 UFLOSC_PROJECT={project} UFLOSC_SERVICE_ACCOUNT={people['robot']} UFLOSC_SERVICE_SECRET_FILE=/run/robot"
        cloud.succeed("echo '[network.robot]' >> /run/cloud.toml")
        status, said = cloud.execute(f"{ROBOT} uflosc preview /run/cloud.toml --json")
        assert status == 2, said
        code = json.loads(said)["code"]
        assert "403" in cloud.fail(f"{ROBOT} uflosc apply /run/cloud.toml --preview {code} 2>&1")
        ask("PUT", f"/projects/{project}/authorizations/operator/account/{people['robot']}", {}, token)
        cloud.succeed(f"{ROBOT} uflosc apply /run/cloud.toml --preview {code}")
        assert "[network.robot]" in cloud.succeed(f"{ROBOT} uflosc describe")

    with subtest("the console is for admins only"):
        scope = f"urn:kernoid:project:id:{project}"
        endpoint = cloud.succeed("curl -s http://login.kernoid.test:8080/.well-known/openid-configuration | jq -r .token_endpoint").strip()

        def robot_token():
            form = f"-d grant_type=client_credentials -d client_id={people['robot']} --data-urlencode client_secret@/run/robot-bare --data-urlencode scope={scope}"
            cloud.succeed("tr -d '\\n' < /run/robot > /run/robot-bare",
                f"(umask 077; curl -sS --fail-with-body {form} {endpoint} | jq -er .access_token > /run/robot-token)")

        def api(method, path, body=None):
            data = f"-d '{json.dumps(body)}'" if body is not None else ""
            said = cloud.succeed(f"curl -sS --fail-with-body -X {method} -H \"authorization: Bearer $(cat /run/robot-token)\" -H 'content-type: application/json' {data} {API}{path}")
            return json.loads(said) if said else None

        def may(role, name, method="PUT"):
            ask(method, f"/projects/{project}/authorizations/{role}/account/{people[name]}", {}, token)

        def console(name, how):
            return json.loads(cloud.succeed(f"console {name}@example.test {vm} {how}"))

        def last():
            """What the history says of consoles, the latest first."""
            return [(change["kind"], change["by_name"], change["what"]) for change in api("GET", "/history") if change["kind"].startswith("console")]

        robot_token()
        host = api("GET", "/cloud")["hosts"][0]["id"]
        vm = api("POST", "/vms", {"name": "mute", "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}", "cpus": 1,
            "memory_mib": 1024, "disk_gib": 4, "host": host, "recipe": "test.nixos.mute", "networks": [], "ssh_keys": []})["id"]
        assert console("ada", "ask")[0] == 409, "it is off"
        api("PUT", f"/vms/{vm}/power", {"on": True})
        cloud.wait_until_succeeds(f"curl -s -H \"authorization: Bearer $(cat /run/robot-token)\" {API}/cloud | jq -e '.consoles[0].problem == null'", timeout=120)
        for name in ["vera", "otto", "nobody"]:
            assert console(name, "ask")[0] == 403, name

    with subtest("a ticket counts once, for half a minute, and from the own page"):
        assert console("ada", "refused") == [403, 403, 403, 403]
        assert last() == []

    with subtest("an admin is root in a machine without a network, and SSH still wants a key"):
        # Not a second time with the same ticket, and nobody beside them.
        assert console("ada", "talk") == [403, 409]
        assert last() == [("console_closed", "ada", "mute"), ("console_opened", "ada", "mute")]
        # How it started is in the journal of the host; what was typed and what it answered is nowhere.
        cloud.succeed("journalctl -u 'uflosc-vm@*' --no-pager | grep -a 'Reached target'")
        cloud.fail("journalctl --no-pager | grep -a 'here-4'")
        cloud.fail("grep -ra 'here-4' /var/lib/uflosc /var/lib/private/uflosc /var/lib/uflosc-host")

    with subtest("the agent opens the console of a machine, and not what controls it"):
        cloud.succeed("sudo -u uflosc-host test -w /run/uflosc-vm/*/console.sock")
        cloud.fail("sudo -u uflosc-host test -w /run/uflosc-vm/*/qmp.sock")
        cloud.fail("sudo -u uflosc-host test -w /run/uflosc-vm/*/serial.sock")
        cloud.fail("sudo -u nobody ls /run/uflosc-vm/*/")

    with subtest("it ends with the login"):
        assert console("ada", "logout") == [4000, "logged_out"]

    def stays(command, end):
        """Opens a console, and says how it ends when this is done."""
        cloud.succeed(f"rm -f /run/open /run/ended; ({command} > /run/ended 2>&1; echo >> /run/ended) > /dev/null 2>&1 &")
        cloud.wait_until_succeeds("test -e /run/open", timeout=90)
        end()
        cloud.wait_until_succeeds("test -s /run/ended", timeout=30)
        return json.loads(cloud.succeed("cat /run/ended"))

    with subtest("it ends when the role is taken away, though the token still counts"):
        may("admin", "robot")
        robot_token()
        assert stays(f"robot-console /run/robot-token {vm}", lambda: may("admin", "robot", "DELETE")) == [4000, "no_role"]

    with subtest("an agent that is replaced lets go of it, and the next one opens it again"):
        ada = f"console ada@example.test {vm} stays"
        assert stays(ada, lambda: cloud.succeed("systemctl restart uflosc-host")) == [4000, "host"]
        cloud.wait_until_succeeds(f"{ada.replace('stays', 'ask')} | grep '^.200'", timeout=60)

    with subtest("a person's ends at once when their sessions are ended in kernoid, as one does who takes their role away"):
        def put_out():
            may("admin", "ada", "DELETE")
            for session in ask("GET", f"/accounts/{people['ada']}/sessions", {}, token)["items"]:
                ask("DELETE", f"/accounts/{people['ada']}/sessions/{session['id']}", {}, token)
        assert stays(ada, put_out) == [4000, "logged_out"]
        assert console("ada", "ask")[0] == 403, "and the next login knows"
        may("admin", "ada")

    with subtest("it ends when consoles are switched off, and when the machine goes off"):
        may("admin", "robot")
        robot_token()
        assert stays(ada, lambda: api("PUT", "/consoles", {"on": False})) == [4000, "switched_off"]
        assert console("ada", "ask")[0] == 409
        api("PUT", "/consoles", {"on": True})
        assert stays(ada, lambda: api("PUT", f"/vms/{vm}/console", {"on": False})) == [4000, "switched_off"]
        assert console("ada", "ask")[0] == 409, "this machine alone"
        api("PUT", f"/vms/{vm}/console", {"on": True})
        assert stays(ada, lambda: api("PUT", f"/vms/{vm}/power", {"on": False})) == [4000, "off"]
        opened = [change for change in last() if change[0] == "console_opened"]
        closed = [change for change in last() if change[0] == "console_closed"]
        assert len(opened) == len(closed) == 8, last()

    with subtest("after a restart the host is still the same one, and everybody signs in again"):
        cloud.succeed("systemctl restart uflosc uflosc-host")
        cloud.wait_for_open_port(18110)
        cloud.wait_for_unit("uflosc-host.service")
        assert cloud.succeed("cat /var/lib/uflosc/invite") == ""
        assert len(json.loads(cloud.succeed("browse vera@example.test"))["cloud"]["hosts"]) == 1
  '';
}
