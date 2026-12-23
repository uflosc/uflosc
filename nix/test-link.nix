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
      images."test.nixos.small" = self.lib.guest system [ ];
    };
  };
in
{
  name = "uflosc-link";

  nodes.gate = {
    imports = [ common ];
    virtualisation.vlans = [ 1 2 ];
    uflosc.gateway.enable = true;
  };
  nodes.home = {
    imports = [ common hypervisor ];
    virtualisation.vlans = [ 1 ];
  };
  nodes.away = { nodes, ... }: {
    imports = [ common hypervisor ];
    virtualisation.vlans = [ 2 ];
    uflosc.hypervisor.managementLayer = false;
    # It reaches the gateway where the others do, and nobody behind it.
    networking.interfaces.eth1.ipv4.routes = [
      { address = nodes.gate.networking.primaryIPAddress; prefixLength = 32; via = (pkgs.lib.head nodes.gate.networking.interfaces.eth2.ipv4.addresses).address; }
    ];
  };

  testScript = { nodes, ... }: ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    GATE = "${nodes.gate.networking.primaryIPAddress}"
    HOME = "${nodes.home.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = home.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None

    def host(name, driver, node, endpoint=None):
        node.wait_for_unit("uflosc-link.service")
        key = node.succeed("uflosc-host key").strip()
        made = api("POST", "/hosts", {"name": name, "system": "linux", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "driver": driver, "endpoint": endpoint, "link_key": key})
        invite = api("POST", "/invites", {"host": made["id"]})["invite"]
        node.succeed(f"echo '{invite}' | uflosc-join")
        node.wait_for_unit("uflosc-host.service")
        return made["id"]

    def plan(name, on, networks):
        return api("POST", "/vms", {"name": name, "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}", "cpus": 1,
            "memory_mib": 512, "disk_gib": 3, "host": on, "recipe": "test.nixos.small", "networks": networks, "ssh_keys": [key]})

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
        host("gate", "gateway", gate, f"{GATE}:51820")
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

    with subtest("it goes on without the management layer"):
        home.succeed("systemctl stop uflosc uflosc-host")
        away.succeed("systemctl restart uflosc-link")
        gate.shutdown()
        gate.start()
        gate.wait_for_unit("multi-user.target")
        reaches(home, web, "db", 90)
        home.succeed("systemctl start uflosc uflosc-host")
        retry(online, timeout_seconds=90)

    with subtest("a machine that leaves a network is not reached there any more"):
        api("DELETE", f"/vms/{db['id']}")
        home.wait_until_fails(at(web, "ping -c 1 -W 2 db"), timeout=60)
        reaches(home, cache, "store")
  '';
}
