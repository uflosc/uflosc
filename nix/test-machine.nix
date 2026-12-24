# SPDX-License-Identifier: AGPL-3.0-or-later
# A machine no hypervisor of uflosc runs, as in omaflake, and one on a hypervisor, in one network: the first links itself
# to the gateway. It gets into its own network and nowhere else, and answers at a web address.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  common = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
  };
  roams = {
    imports = [ self.nixosModules.machine ];
    virtualisation.vlans = [ 1 ];
    users.users.ada = { isNormalUser = true; };
    environment.systemPackages = [ pkgs.wireguard-tools ];
    uflosc.machine = { enable = true; user = "ada"; };
    networking.firewall.allowedTCPPorts = [ 80 ];
    systemd.services.page = {
      wantedBy = [ "multi-user.target" ];
      script = "mkdir -p /run/page; cat /proc/sys/kernel/hostname > /run/page/index.html; exec ${pkgs.lib.getExe pkgs.darkhttpd} /run/page --port 80";
    };
  };
in
{
  name = "uflosc-machine";

  nodes.gate = {
    imports = [ common ];
    virtualisation.vlans = [ 1 ];
    uflosc.gateway.enable = true;
    uflosc.ways.authority = "internal";
  };
  nodes.home = { nodes, ... }: {
    imports = [ common ];
    virtualisation = { vlans = [ 1 ]; cores = 4; memorySize = 3072; diskSize = 12288; qemu.options = [ "-cpu host" ]; };
    uflosc.hypervisor = { enable = true; agentsUrl = "http://${nodes.home.networking.primaryIPAddress}:18111"; images."test.nixos.small" = self.lib.guest system [ ]; };
  };
  nodes.one = roams;
  nodes.two = roams;

  testScript = { nodes, ... }: ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    GATE = "${nodes.gate.networking.primaryIPAddress}"
    HOME = "${nodes.home.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None

    ARCH = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}"

    def host(name, driver, endpoint=None, key=None):
        return api("POST", "/hosts", {"name": name, "system": "linux", "arch": ARCH, "driver": driver, "endpoint": endpoint, "link_key": key})["id"]

    def wish(name, on, networks, ways=[]):
        return {"name": name, "system": "nixos", "arch": ARCH, "cpus": 1, "memory_mib": 512, "disk_gib": 3, "host": on,
            "recipe": "test.nixos.small", "networks": networks, "ssh_keys": [key], "ways": ways}

    def join(node, vm):
        invite = api("POST", "/invites", {"vm": vm["id"]})["invite"]
        node.succeed(f"echo '{invite}' > /tmp/invite; chmod 644 /tmp/invite")
        node.succeed("runuser -l ada -c 'uflosc-agent join < /tmp/invite'")

    def address(vm, at=0):
        return vm["interfaces"][at]["address"]

    def at(vm, command):
        return f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 root@{address(vm)} '{command}'"

    start_all()
    for node in [gate, home, one, two]:
        node.wait_for_unit("multi-user.target")
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q test.nixos.small", timeout=60)
    home.wait_until_succeeds(f"curl -s {API}/cloud | grep -q '\"home\":\"'", timeout=30)
    home.succeed("mkdir -p /root; ssh-keygen -q -t ed25519 -N ''' -f /root/key")
    key = home.succeed("cat /root/key.pub").strip()
    here = api("GET", "/cloud")["home"]

    with subtest("a gateway joins, and a machine on the hypervisor starts"):
        gate.wait_for_unit("uflosc-link.service")
        gateway = host("gate", "gateway", f"{GATE}:51820", gate.succeed("uflosc-host key").strip())
        invite = api("POST", "/invites", {"host": gateway})["invite"]
        gate.succeed(f"echo '{invite}' | uflosc-join")
        laptop = host("laptop", "omaflake")
        inside = api("POST", "/networks", {"name": "inside", "cidr": None})["id"]
        back = api("POST", "/networks", {"name": "back", "cidr": None})["id"]
        db = api("POST", "/vms", wish("db", here, [inside]))
        api("PUT", f"/vms/{db['id']}/power", {"on": True})
        home.wait_until_succeeds(at(db, "true"), timeout=180)

    with subtest("a machine elsewhere gets into its network by itself, with names in both directions"):
        web = api("POST", "/vms", wish("one", laptop, [inside]))
        other = api("POST", "/vms", wish("two", laptop, [back]))
        join(one, web)
        join(two, other)
        one.wait_until_succeeds("ping -c 1 -W 2 db.inside.internal", timeout=90)
        one.succeed("ping -c 1 -W 5 db")
        home.wait_until_succeeds(at(db, "ping -c 1 -W 2 one"), timeout=60)
        home.wait_until_succeeds(at(db, f"ping -c 1 -W 2 {address(web)}"), timeout=30)

    with subtest("a gateway that starts anew is back soon, also for a machine that has nothing to say to it"):
        # It begins a new session, which would be good for two minutes and more, and the gateway forgets it.
        one.succeed("systemctl restart uflosc-machine-link")
        one.wait_until_succeeds("test $(wg show uflosc-wg latest-handshakes | cut -f 2) -gt 0", timeout=20)
        gate.shutdown()
        gate.start()
        gate.wait_for_unit("uflosc-link.service")
        theirs = one.succeed("cat /var/lib/uflosc-machine/public").strip()
        gate.wait_until_succeeds(f"wg show uflosc-wg latest-handshakes | grep -F '{theirs}' | grep -qv '\\s0$'", timeout=40)

    with subtest("the agent is no root, and nobody reads the private key"):
        one.fail("runuser -u ada -- cat /var/lib/uflosc-machine/key")
        private = one.succeed("cat /var/lib/uflosc-machine/key").strip()
        home.fail(f"grep -rF '{private}' /var/lib/uflosc")

    with subtest("it gets nowhere else"):
        def misses(node, target):
            node.fail(f"ping -c 2 -W 2 {target}")
        two.wait_until_succeeds(f"ip -4 address show dev uflosc-wg | grep -qF {address(other)}", timeout=60)
        misses(one, address(other))
        # Even one that changes its own link by hand: what the gateway lets through counts.
        hosts = [host["link"]["address"] for host in api("GET", "/cloud")["hosts"] if host["link"]]
        assert len(hosts) == 2, hosts
        theirs = gate.succeed("uflosc-host key").strip()
        allowed = ",".join(f"{to}/32" for to in [address(db), address(web), *hosts])
        def by_hand():
            two.succeed(f"systemctl stop uflosc-agent; wg set uflosc-wg peer {theirs} allowed-ips {allowed}")
            for to in [address(db), address(web), *hosts]:
                two.succeed(f"ip route replace {to}/32 dev uflosc-wg src {address(other)}")
                misses(two, to)
        by_hand()
        two.fail(f"curl -s -m 5 http://{hosts[0]}:18111/")
        two.fail(f"curl -s -m 5 http://{hosts[1]}:18111/")
        two.succeed("systemctl restart uflosc-machine-link uflosc-agent")
        # Both in one network reach each other through the gateway.
        other = api("PUT", f"/vms/{other['id']}", wish("two", laptop, [back, inside]))
        two.wait_until_succeeds("ping -c 1 -W 2 one.inside.internal", timeout=90)
        two.succeed("ping -c 1 -W 5 db")
        # Closed, there is no way there either, neither at the gateway nor at the hypervisor.
        api("PUT", f"/networks/{inside}", {"name": "inside", "closed": True})
        two.wait_until_fails("ping -c 1 -W 2 one.inside.internal", timeout=90)
        two.wait_until_fails("ping -c 1 -W 2 db.inside.internal", timeout=90)
        # But for what a rule allows: from one that links itself to a machine on the hypervisor, back, and between two such.
        def rule(source, target, *services):
            def side(it):
                return {"kind": "vm", "id": it["id"]} if isinstance(it, dict) else {"kind": "network", "id": it}
            return api("POST", "/rules", {"from": side(source), "to": side(target), "services": list(services), "note": ""})["id"]
        def in_force():
            retry(lambda _: all(agent["ruled"] for agent in api("GET", "/cloud")["host_agents"]), timeout_seconds=60)
        HTTP, PING = {"kind": "tcp", "from": 80, "to": 80}, {"kind": "ping"}
        def only_what_is_allowed(name):
            two.wait_until_succeeds(f"ping -c 1 -W 2 {name('db', 'inside')}", timeout=90)
            home.wait_until_succeeds(at(db, f"curl -s -m 2 http://{name('two', two_in)}/ | grep -q two"), timeout=90)
            two.wait_until_succeeds(f"curl -s -m 2 http://{name('one', 'inside')}/ | grep -q one", timeout=90)
            two.fail(f"ping -c 2 -W 2 {address(web)}")
            home.fail(at(db, f"ping -c 2 -W 2 {address(other, -1)}"))
            one.fail(f"curl -s -m 3 http://{address(other, -1)}/")
            one.fail(f"ping -c 2 -W 2 {address(db)}")
        rules = [rule(other, db, PING), rule(db, other, HTTP), rule(other, web, HTTP)]
        in_force()
        two_in = "inside"
        only_what_is_allowed(lambda name, network: f"{name}.{network}.internal")
        # The same from another network, with the gateway started anew and nobody to ask.
        other = api("PUT", f"/vms/{other['id']}", wish("two", laptop, [back]))
        in_force()
        two_in = "back"
        only_what_is_allowed(lambda name, network: f"{name}.{network}.internal")
        home.succeed("systemctl stop uflosc")
        gate.shutdown()
        gate.start()
        gate.wait_for_unit("multi-user.target")
        only_what_is_allowed(lambda name, network: f"{name}.{network}.internal")
        home.succeed("systemctl start uflosc")
        home.wait_for_open_port(18110, "127.0.0.1")
        retry(lambda _: len([agent for agent in api("GET", "/cloud")["host_agents"] if agent["online"]]) == 2, timeout_seconds=90)
        for id in rules:
            api("DELETE", f"/rules/{id}")
        in_force()
        # Its way there goes too; without it, the question would leave through another card and say nothing.
        two.wait_until_fails("grep -qF db.inside /etc/hosts", timeout=90)
        by_hand()
        home.fail(at(db, f"curl -s -m 3 http://{address(other)}/"))
        two.succeed("systemctl restart uflosc-machine-link uflosc-agent")
        other = api("PUT", f"/vms/{other['id']}", wish("two", laptop, [back, inside]))
        api("PUT", f"/networks/{inside}", {"name": "inside", "closed": False})
        two.wait_until_succeeds("ping -c 1 -W 2 one.inside.internal && ping -c 1 -W 2 db.inside.internal", timeout=90)
        api("PUT", f"/vms/{other['id']}", wish("two", laptop, [back]))
        two.wait_until_fails("grep -qF db.inside /etc/hosts", timeout=90)

    with subtest("a web address leads to it"):
        def page(name):
            return f"curl -sk -m 5 --fail --resolve {name}:443:{GATE} https://{name}/"
        api("PUT", f"/vms/{web['id']}", wish("one", laptop, [inside], [{"name": "one.example.org", "port": 80, "host": gateway}]))
        two.wait_until_succeeds(page("one.example.org") + " | grep -q one", timeout=90)
        # Nothing new gets from it to the gateway on that way.
        one.fail(f"curl -sk -m 5 https://{hosts[0]}/")
        one.fail(f"curl -sk -m 5 https://{hosts[1]}/")

    with subtest("it goes on without the agents and the management layer, and after a restart"):
        home.succeed("systemctl stop uflosc")
        one.succeed("systemctl stop uflosc-agent")
        gate.succeed("systemctl restart uflosc-link")
        one.succeed("systemctl restart uflosc-machine-link")
        one.wait_until_succeeds("ping -c 1 -W 2 db", timeout=60)
        one.shutdown()
        one.start()
        one.wait_until_succeeds("ping -c 1 -W 2 db", timeout=90)
        home.succeed("systemctl start uflosc")
        home.wait_for_open_port(18110, "127.0.0.1")

    with subtest("a machine that leaves its network has no link any more"):
        api("PUT", f"/vms/{web['id']}", wish("one", laptop, []))
        one.wait_until_fails("ip link show dev uflosc-wg", timeout=90)
        one.fail("grep -q uflosc /etc/hosts")
        home.wait_until_fails(at(db, f"ping -c 1 -W 2 {address(web)}"), timeout=60)
  '';
}
