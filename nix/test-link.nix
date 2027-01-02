# SPDX-License-Identifier: AGPL-3.0-or-later
# Two hosts that cannot reach each other, and a gateway both reach: it joins through its own link, and then one network
# spans both hosts, with names – and still no way leads from one network into another.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
  hypervisor = {
    virtualisation = { cores = 4; memorySize = 3072; diskSize = 12288; qemu.options = [ "-cpu host" ]; };
    uflosc.hypervisor = {
      enable = true;
      images."test.nixos.small" = self.lib.guest system [
        # A page, and what must not be reached from outside.
        ({ pkgs, ... }: {
          networking.firewall.allowedTCPPorts = [ 80 81 ];
          systemd.services = pkgs.lib.genAttrs [ "page-80" "page-81" ] (name: {
            wantedBy = [ "multi-user.target" ];
            script = "mkdir -p /run/${name}; cat /proc/sys/kernel/hostname > /run/${name}/index.html; exec ${pkgs.lib.getExe pkgs.darkhttpd} /run/${name} --port ${pkgs.lib.removePrefix "page-" name}";
          });
        })
      ];
    };
  };
in
{
  name = "uflosc-link";

  nodes.gate = {
    imports = [ common ];
    virtualisation.vlans = [ 1 2 ];
    uflosc.gateway.enable = true;
    # As on a real one: its port stays with it.
    services.openssh.enable = true;
    uflosc.ways.authority = "internal";
  };
  nodes.home = {
    imports = [ common hypervisor ];
    virtualisation.vlans = [ 1 ];
  };
  nodes.away = { nodes, ... }: {
    imports = [ common hypervisor ];
    virtualisation.vlans = [ 2 ];
    environment.systemPackages = [ pkgs.dig ];
    uflosc.hypervisor.managementLayer = false;
    # It reaches the gateway where the others do, and nobody behind it.
    networking.interfaces.eth1.ipv4.routes = [
      { address = nodes.gate.networking.primaryIPAddress; prefixLength = 32; via = (pkgs.lib.head nodes.gate.networking.interfaces.eth2.ipv4.addresses).address; }
    ];
  };

  testScript = { nodes, ... }: ''
    import json
    import time

    API = "http://127.0.0.1:18110/api/v1"
    GATE = "${nodes.gate.networking.primaryIPAddress}"
    GATE6 = "${nodes.gate.networking.primaryIPv6Address}"
    HOME = "${nodes.home.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def host(name, driver, node, endpoint=None, zones=[]):
        node.wait_for_unit("uflosc-link.service")
        key = node.succeed("uflosc-host key").strip()
        made = api("POST", "/hosts", {"name": name, "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "driver": driver, "endpoint": endpoint, "ipv6": endpoint and GATE6, "link_key": key, "zones": zones})
        invite = api("POST", "/invites", {"host": made["id"]})["invite"]
        node.succeed(f"echo '{invite}' | uflosc-join")
        node.wait_for_unit("uflosc-host.service")
        return made["id"]

    def plan(name, on, networks):
        return api("POST", "/vms", wish(name, on, networks))

    def wish(name, on, networks, ways=[], ports=[]):
        return {"name": name, "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}", "cpus": 1,
            "memory_mib": 512, "disk_gib": 3, "host": on, "recipe": "test.nixos.small", "networks": networks, "ssh_keys": [key], "ways": ways, "ports": ports}

    def at(vm, command):
        return f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 root@{address(vm)} '{command}'"

    def address(vm):
        return vm["interfaces"][0]["address"]

    def reaches(node, vm, target, seconds=60):
        node.wait_until_succeeds(at(vm, f"ping -c 1 -W 2 {target}"), timeout=seconds)

    def misses(node, vm, target):
        node.succeed(at(vm, "true"))
        node.fail(at(vm, f"ping -c 2 -W 2 {target}"))

    start_all()
    for node in [gate, home, away]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q test.nixos.small", timeout=60)
    home.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
    key = home.succeed("cat /root/key.pub").strip()
    away.succeed("mkdir -p /root")
    away.succeed(f"echo '{home.succeed('base64 -w0 /root/key').strip()}' | base64 -d > /root/key && chmod 600 /root/key")

    with subtest("the hosts do not reach each other, both reach the gateway"):
        away.succeed(f"ping -c 1 -W 5 {GATE}")
        home.succeed(f"ping -c 1 -W 5 {GATE}")
        away.fail(f"ping -c 2 -W 2 {HOME}")

    with subtest("the gateway joins through its link, then a host through the gateway"):
        home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=30)
        gateway = host("gate", "gateway", gate, f"{GATE}:51820", ["example.org"])
        there = host("away", "hypervisor", away)
        here = api("GET", "/cloud")["home"]
        def online(_):
            agents = api("GET", "/cloud")["host_agents"]
            return len(agents) == 3 and all(agent["online"] and not agent["facts"]["problem"] for agent in agents)
        retry(online, timeout_seconds=60)

    with subtest("the private key is for root only, the cloud knows the public one"):
        for node in [gate, home, away]:
            node.fail("runuser -u uflosc-host -- cat /var/lib/uflosc-link/key")
        private = home.succeed("cat /var/lib/uflosc-link/key").strip()
        home.fail(f"grep -rF '{private}' /var/lib/uflosc /var/lib/uflosc-host /var/lib/uflosc-networks")

    with subtest("a gateway that starts anew is back soon, also for a host that has nothing to say to it"):
        # The hosts begin a new session, which would be good for two minutes and more, and the gateway forgets it. It cannot
        # begin one itself: it does not know where the hosts are.
        for node in [home, away]:
            node.succeed("wg set uflosc-wg peer $(wg show uflosc-wg peers) remove && systemctl restart uflosc-link")
            node.wait_until_succeeds("test $(wg show uflosc-wg latest-handshakes | cut -f 2) -gt 0", timeout=20)
        links = [host["link"]["address"] for host in api("GET", "/cloud")["hosts"] if host["id"] != gateway]
        assert len(links) == 2, links
        gate.shutdown()
        gate.start()
        gate.wait_for_unit("uflosc-link.service")
        began = time.monotonic()
        for link in links:
            gate.wait_until_succeeds(f"ping -c 1 -W 1 {link}", timeout=40)
            print(f"{link} is back after {time.monotonic() - began:.0f} s")
        retry(online, timeout_seconds=60)

    with subtest("one network spans both hosts, with names"):
        inside = api("POST", "/networks", {"name": "inside", "cidr": None})["id"]
        back = api("POST", "/networks", {"name": "back", "cidr": None})["id"]
        web, cache = plan("web", here, [inside]), plan("cache", here, [back])
        db, store = plan("db", there, [inside]), plan("store", there, [back])
        for vm in [web, cache, db, store]:
            api("PUT", f"/vms/{vm['id']}/power", {"on": True})
        for node, vm in [(home, web), (home, cache), (away, db), (away, store)]:
            node.wait_until_succeeds(at(vm, "true"), timeout=180)
        reaches(home, web, "db")
        reaches(home, web, "db.inside.internal")
        reaches(away, db, "web")
        reaches(home, cache, "store")

    with subtest("much goes through, not only small packets"):
        home.succeed(at(web, "head -c 20000000 /dev/zero > /tmp/much"))
        away.succeed(f"scp -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null /root/key root@{address(db)}:/root/key")
        away.succeed(at(db, f"timeout 60 scp -i /root/key -o StrictHostKeyChecking=no root@{address(web)}:/tmp/much /tmp/much && test $(stat -c %s /tmp/much) = 20000000"))

    with subtest("from one network into another there is no way, on no host"):
        misses(home, web, address(store))
        misses(home, web, address(cache))
        misses(away, db, address(cache))
        others = [host["link"]["address"] for host in api("GET", "/cloud")["hosts"] if host["id"] != here]
        assert len(others) == 2, others
        for other in others:
            home.succeed(f"ping -c 1 -W 5 {other}")
            misses(home, web, other)
        for vm in [web, db]:
            gate.fail(f"ping -c 2 -W 2 {address(vm)}")

    with subtest("a closed network is closed between the hosts too"):
        def close(closed):
            api("PUT", f"/networks/{inside}", {"name": "inside", "closed": closed})
        close(True)
        home.wait_until_fails(at(web, "ping -c 1 -W 2 db"), timeout=60)
        away.wait_until_fails(at(db, "ping -c 1 -W 2 web"), timeout=60)
        reaches(home, cache, "store")

    def rule(source, target, *services):
        def side(it):
            return {"kind": "vm", "id": it["id"]} if isinstance(it, dict) else {"kind": "network", "id": it}
        return api("POST", "/rules", {"from": side(source), "to": side(target), "services": list(services), "note": ""})["id"]

    def in_force():
        def ruled(_):
            return all(agent["ruled"] for agent in api("GET", "/cloud")["host_agents"])
        retry(ruled, timeout_seconds=60)

    HTTP = {"kind": "tcp", "from": 80, "to": 80}
    everybody = {"web": (home, web), "cache": (home, cache), "db": (away, db), "store": (away, store)}

    # Every machine asks every other for everything, and what comes of it is what the plan says.
    def as_planned():
        reached = set()
        for name, (node, vm) in everybody.items():
            node.succeed(at(vm, "true"))
            for other, (_, target) in everybody.items():
                if name == other:
                    continue
                for service in ["ping", "tcp/80", "tcp/81"]:
                    ask = f"ping -c 1 -W 2 {address(target)}" if service == "ping" else f"curl -s -m 2 http://{address(target)}:{service[4:]}/"
                    got = node.execute(at(vm, ask))[0] == 0
                    planned = api("GET", f"/reach?from={vm['id']}&to={target['id']}&service={service}")["allowed"]
                    assert got == planned, f"{name} -> {other}, {service}: {got}, planned {planned}"
                    if got:
                        reached.add((name, other, service))
        return reached

    with subtest("rules count between the hosts, in a closed network and into another one, by name"):
        rules = [rule(web, db, HTTP), rule(db, back, {"kind": "ping"}), rule(store, web, HTTP)]
        in_force()
        home.wait_until_succeeds(at(web, "curl -s -m 2 http://db/ | grep -q db"), timeout=30)
        away.wait_until_succeeds(at(db, "ping -c 1 -W 2 cache.back.internal"), timeout=30)
        away.succeed(at(store, "curl -s -m 2 http://web.inside.internal/ | grep -q web"))
        assert as_planned() == {("web", "db", "tcp/80"), ("db", "cache", "ping"), ("db", "store", "ping"),
            ("store", "web", "tcp/80"), *((a, b, s) for a, b in [("cache", "store"), ("store", "cache")] for s in ["ping", "tcp/80", "tcp/81"])}

    with subtest("either end alone keeps out what no rule allows"):
        # Whatever one host lets through by mistake, the other does not.
        for node, source, sender, target in [(home, web, "away", store), (away, db, "home", cache)]:
            node.succeed("${pkgs.nftables}/bin/nft 'add rule inet uflosc allowed iifname \"un-*\" accept'")
            node.succeed(at(source, "true"))
            node.fail(at(source, f"curl -s -m 3 http://{address(target)}:81/"))
            node.succeed("systemctl reload uflosc-guard")

    with subtest("taken back, they end, and what goes on ends too"):
        ping = rule(web, db, {"kind": "ping"})
        in_force()
        home.wait_until_succeeds(at(web, "ping -c 1 -W 2 db"), timeout=30)
        def answers():
            return int(home.succeed(at(web, "grep -c ttl= /tmp/hold || true")))
        home.succeed(at(web, "systemd-run --unit hold sh -c \"exec $(command -v ping) -i 0.2 db > /tmp/hold\""))
        home.sleep(2)
        before = answers()
        home.sleep(2)
        assert answers() > before > 0
        for id in [ping, *rules]:
            api("DELETE", f"/rules/{id}")
        in_force()
        before = answers()
        home.sleep(3)
        assert answers() == before, "a ping that went on still does"
        home.succeed(at(web, "systemctl is-active hold && systemctl stop hold"))
        assert len(as_planned()) == 6

    with subtest("open again, all reach each other"):
        close(False)
        in_force()
        reaches(home, web, "db")
        reaches(away, db, "web")

    with subtest("a web address leads to its machine, and to nothing else there"):
        def page(name, more=""):
            return f"curl -sk -m 5 --fail {more} --resolve {name}:443:{GATE} --resolve {name}:80:{GATE} https://{name}/"
        for port in [80, 443]:
            home.fail(f"curl -sk -m 5 http://{GATE}:{port}/")
        ways = [{"name": "www.example.org", "port": 80, "host": gateway}]
        api("PUT", f"/vms/{web['id']}", wish("web", here, [inside], ways))
        away.wait_until_succeeds(page("www.example.org") + " | grep -q web", timeout=60)
        away.succeed(page("www.example.org", "-L").replace("https://", "http://") + " | grep -q web")
        away.fail(page("other.example.org"))
        # Over IPv6 too, although the machine has none.
        home.succeed(page("www.example.org").replace(GATE, f"[{GATE6}]") + " | grep -q web")
        assert away.succeed(f"dig +short @{GATE} www.example.org AAAA").strip() == GATE6
        gate.succeed(f"curl -s -m 5 --fail http://{address(web)}/")
        gate.fail(f"curl -s -m 5 http://{address(web)}:81/")
        gate.fail(f"curl -s -m 5 http://{address(db)}/")
        # Another one, without an interruption for the first.
        def leads(name):
            return away.succeed(f"dig +short +time=2 +tries=1 @{GATE} {name}").strip()
        assert leads("www.example.org") == GATE and leads("ns.example.org") == GATE
        assert leads("db.example.org") == "" and "NXDOMAIN" in away.succeed(f"dig @{GATE} db.example.org")
        assert "REFUSED" in away.succeed(f"dig @{GATE} example.com"), "it answers for its own zones only"
        # What an administrator writes into the zone is there too, and the web address stays.
        dkim = "k" * 600
        for name, data in [
            ("example.org", {"type": "MX", "preference": 10, "server": "mail.example.org"}),
            ("example.org", {"type": "TXT", "text": 'v=spf1 mx "-all"'}),
            ("s1._domainkey.example.org", {"type": "TXT", "text": dkim}),
        ]:
            api("POST", "/records", {"name": name, "data": data})
        away.wait_until_succeeds(f"dig +tcp +short +time=2 @{GATE} s1._domainkey.example.org TXT | tr -d '\" \n' | grep -qx {dkim}", timeout=60)
        assert away.succeed(f"dig +short @{GATE} example.org MX").strip() == "10 mail.example.org."
        assert away.succeed(f"dig +short @{GATE} example.org TXT").strip() == r'"v=spf1 mx \"-all\""'
        assert leads("www.example.org") == GATE
        started = gate.succeed("systemctl show -P MainPID uflosc-ways")
        api("PUT", f"/vms/{db['id']}", wish("db", there, [inside], [{"name": "db.example.org", "port": 81, "host": gateway}]))
        home.wait_until_succeeds(page("db.example.org") + " | grep -q db", timeout=60)
        home.succeed(page("www.example.org"))
        assert leads("db.example.org") == GATE and "aa" in away.succeed(f"dig +tcp @{GATE} db.example.org | grep flags")
        assert started == gate.succeed("systemctl show -P MainPID uflosc-ways")
        api("PUT", f"/vms/{db['id']}", wish("db", there, [inside]))
        home.wait_until_fails(page("db.example.org"), timeout=60)
        gate.wait_until_fails(f"curl -s -m 5 http://{address(db)}:81/", timeout=60)

    with subtest("a port of the gateway leads to SSH in a machine, over IPv4 and IPv6"):
        def ssh(port, command, at=GATE):
            return f"ssh -p {port} -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 root@{at} '{command}'"
        def lead(*ports):
            wanted = [{"host": gateway, "outside": outside, "inside": inside} for outside, inside in ports]
            api("PUT", f"/vms/{web['id']}", wish("web", here, [inside], ways, wanted))
        def gate_says():
            agents = {agent["host"]: agent for agent in api("GET", "/cloud")["host_agents"]}
            return agents[gateway]["facts"]["ports"]
        # Something on the gateway listens for itself, behind its firewall, and stays there.
        gate.succeed("systemd-run --unit own ${pkgs.lib.getExe pkgs.darkhttpd} /etc --port 2300")
        gate.wait_for_open_port(2300)
        away.fail(ssh(2222, "true"))
        lead((2222, 22), (2300, 22), (22, 22))
        away.wait_until_succeeds(ssh(2222, "hostname") + " | grep -qx web", timeout=60)
        home.succeed(ssh(2222, "hostname", GATE6) + " | grep -qx web")
        retry(lambda _: sorted(it["port"] for it in gate_says()) == [22, 2300], timeout_seconds=60)
        print(gate_says())
        away.fail(f"curl -s -m 5 http://{GATE}:2300/")
        # Only that port of the machine, and only from the gateway.
        gate.succeed(f"nc -z -w 3 {address(web)} 22")
        gate.fail(f"curl -s -m 5 http://{address(web)}:81/")
        gate.fail(f"nc -z -w 3 {address(db)} 22")

    with subtest("strangers with a wrong key do not keep out those with the right one"):
        # The machine sees the address of the gateway for all of them.
        away.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/other")
        for _ in range(12):
            away.fail(ssh(2222, "true").replace("/root/key", "/root/other"))
        away.succeed(ssh(2222, "hostname") + " | grep -qx web")

    with subtest("much goes through it, and a session outlives a change at another port, but not its own"):
        away.succeed(f"timeout 60 {ssh(2222, 'cat /tmp/much')} | wc -c | grep -qx 20000000")
        away.succeed("systemd-run --unit held " + ssh(2222, "sleep 600").replace("ssh ", "${pkgs.openssh}/bin/ssh ", 1))
        home.wait_until_succeeds(at(web, "pgrep -x sleep"), timeout=30)
        lead((2222, 22), (2223, 81))
        away.wait_until_succeeds(f"curl -s -m 5 http://{GATE}:2223/ | grep -q web", timeout=60)
        # The link and its firewall start anew, as with every new machine: the port is still open, and so is the session.
        gate.succeed("systemctl restart uflosc-link")
        away.wait_until_succeeds(ssh(2222, "true"), timeout=30)
        away.succeed("systemctl is-active held")
        lead((2223, 81))
        away.wait_until_fails("systemctl is-active held", timeout=60)
        away.fail(ssh(2222, "true"))
        away.succeed(f"curl -s -m 5 http://{GATE}:2223/ | grep -q web")
        lead((2222, 22))
        away.wait_until_succeeds(ssh(2222, "true"), timeout=60)
        away.fail(f"curl -s -m 5 http://{GATE}:2223/")

    with subtest("it goes on without the management layer"):
        rule(web, store, HTTP)
        in_force()
        home.succeed("systemctl stop uflosc uflosc-host")
        away.succeed("systemctl restart uflosc-link")
        gate.shutdown()
        gate.start()
        gate.wait_for_unit("multi-user.target")
        reaches(home, web, "db", 90)
        # The rules came back too, and the gateway only has them for others.
        home.succeed(at(web, f"curl -s -m 5 http://{address(store)}/ | grep -q store"))
        misses(home, web, address(store))
        away.wait_until_succeeds(page("www.example.org") + " | grep -q web", timeout=60)
        away.wait_until_succeeds(f"dig +short +time=2 @{GATE} www.example.org | grep -qF {GATE}", timeout=30)
        away.wait_until_succeeds(ssh(2222, "true"), timeout=60)
        home.succeed("systemctl start uflosc uflosc-host")
        retry(online, timeout_seconds=90)
        api("PUT", f"/vms/{web['id']}", wish("web", here, [inside]))
        gate.wait_until_fails("systemctl is-active uflosc-ways", timeout=60)
        gate.wait_until_fails("systemctl is-active uflosc-ports", timeout=60)
        away.fail(ssh(2222, "true"))
        # The machine's host hears of it on its own, up to some seconds later.
        gate.wait_until_fails(f"curl -s -m 5 http://{address(web)}/", timeout=60)

    with subtest("a machine that leaves a network is not reached there any more"):
        for id in [it["id"] for it in api("GET", "/cloud")["rules"]]:
            api("DELETE", f"/rules/{id}")
        api("DELETE", f"/vms/{db['id']}")
        home.wait_until_fails(at(web, "ping -c 1 -W 2 db"), timeout=60)
        reaches(home, cache, "store")
  '';
}
