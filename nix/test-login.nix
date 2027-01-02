# SPDX-License-Identifier: AGPL-3.0-or-later
# A hypervisor whose designer wants a login, and a running kernoid as the provider: the host still joins its own cloud,
# nobody gets in without a login, and the roles in kernoid's project say who may do what – in the browser, at a command line
# and for a service account.
{ self, kernoid, pkgs }:

let
  password = "a password for this test only";
  # The browser of somebody who logs in: `browse ADDRESS` walks the login as a browser and kernoid's login page do, then
  # says what this person sees and may change.
  browse = pkgs.writers.writePython3Bin "browse" { doCheck = false; } ''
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

    sees, _, cloud = ask("GET", f"{HERE}/api/v1/cloud")
    forged = ask("POST", f"{HERE}/api/v1/networks", {"name": "forged"})[0]
    network = ask("POST", f"{HERE}/api/v1/networks", {"name": sys.argv[1].split("@")[0]}, kernoid_csrf="1")[0]
    invite = ask("POST", f"{HERE}/api/v1/invites", {}, kernoid_csrf="1")[0]
    expect(200, ask("POST", f"{HERE}/auth/logout", kernoid_csrf="1"))
    after = ask("GET", f"{HERE}/api/v1/cloud")[0]
    print(json.dumps({"sees": sees, "forged": forged, "network": network, "invite": invite, "after": after,
                      "cloud": cloud if sees == 200 else None}))
  '';
in
{
  name = "uflosc-login";

  nodes.provider = {
    imports = [ kernoid.nixosModules.kernoid ];
    virtualisation = { memorySize = 2048; diskSize = 4096; };
    environment.etc."kernoid/secrets.env" = {
      mode = "0400";
      text = "KERNOID__ENCRYPTION__MAIN_KEY=000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    };
    services.kernoid = {
      enable = true;
      environmentFiles = [ "/etc/kernoid/secrets.env" ];
      openFirewall = true;
      settings = {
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
    virtualisation = { memorySize = 2048; qemu.options = [ "-cpu host" ]; };
    environment.systemPackages = [ browse pkgs.jq ];
    uflosc.hypervisor = {
      enable = true;
      login = {
        issuer = "http://login.kernoid.test:8080";
        clientId = "THE-CLIENT-ID";
        cliClientId = "THE-CLI-ID";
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
        app = admin(f"app add {project} --name uflosc --redirect-uri http://127.0.0.1:18110/auth/callback")
        client = re.findall(r"client_id: +(\S+)", app)[0]
        secret = re.findall(r"^secret: +(\S+)", app, re.M)[0]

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

    with subtest("after a restart the host is still the same one, and everybody signs in again"):
        cloud.succeed("systemctl restart uflosc uflosc-host")
        cloud.wait_for_open_port(18110)
        cloud.wait_for_unit("uflosc-host.service")
        assert cloud.succeed("cat /var/lib/uflosc/invite") == ""
        assert len(json.loads(cloud.succeed("browse vera@example.test"))["cloud"]["hosts"]) == 1
  '';
}
