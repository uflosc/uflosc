# SPDX-License-Identifier: AGPL-3.0-or-later
# The networks of the plan on one host: machines reach each other by name in a network they share, and in no other way;
# all reach the outside, and the outside reaches none.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
in
{
  name = "uflosc-network";

  nodes.outside = { };
  nodes.machine = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    virtualisation = { cores = 4; memorySize = 6144; diskSize = 16384; qemu.options = [ "-cpu host" ]; };
    uflosc.hypervisor = {
      enable = true;
      images."test.nixos.small" = self.lib.guest system [ ];
    };
  };

  testScript = { nodes, ... }: ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    OUTSIDE = "${nodes.outside.networking.primaryIPAddress}"
    HOST = "${nodes.machine.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = machine.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None

    def plan(name, networks):
        return {"name": name, "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}", "cpus": 1,
            "memory_mib": 512, "disk_gib": 3, "host": host, "recipe": "test.nixos.small", "networks": networks, "ssh_keys": [key]}

    def made(vm):
        return next((m for m in api("GET", "/cloud")["host_agents"][0]["machines"] if m["id"] == vm["id"]), None)

    def power(on, *vms):
        for vm in vms:
            api("PUT", f"/vms/{vm['id']}/power", {"on": on})
        for vm in vms:
            def there(_):
                is_ = made(vm)
                if is_ and is_["problem"]:
                    raise Exception(is_["problem"])
                return bool(is_) and is_["phase"] == ("running" if on else "stopped")
            retry(there, timeout_seconds=120)

    def at(address, command):
        return f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 root@{address} '{command}'"

    def address(vm, n=0):
        return vm["interfaces"][n]["address"]

    def reaches(source, target):
        machine.succeed(at(source, f"ping -c 1 -W 5 {target}"))

    def misses(source, target):
        machine.succeed(at(source, "true"))
        machine.fail(at(source, f"ping -c 2 -W 2 {target}"))

    start_all()
    machine.wait_for_unit("multi-user.target")
    outside.wait_for_unit("multi-user.target")
    machine.wait_until_succeeds(f"curl -s {API}/cloud | grep -q test.nixos.small", timeout=60)
    machine.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
    key = machine.succeed("cat /root/key.pub").strip()
    host = api("GET", "/cloud")["hosts"][0]["id"]
    inside = api("POST", "/networks", {"name": "inside", "cidr": None})["id"]
    back = api("POST", "/networks", {"name": "back", "cidr": None})["id"]

    with subtest("machines start in their networks, with the addresses of the plan"):
        web, db, store, one, two = [api("POST", "/vms", plan(name, networks)) for name, networks in
            [("web", [inside]), ("db", [inside, back]), ("store", [back]), ("one", []), ("two", [])]]
        power(True, web, db, store, one, two)
        for vm in [web, db, store]:
            machine.wait_until_succeeds(at(address(vm), "true"), timeout=90)
        assert machine.succeed(at(address(web), "hostname")).strip() == "web"

    with subtest("in one network they reach each other, by name"):
        for name in ["db", "db.inside.internal", address(db)]:
            reaches(address(web), name)
        reaches(address(db), "web")
        reaches(address(db), "store.back.internal")
        reaches(address(store), "db")

    with subtest("from one network into another there is no way"):
        misses(address(web), address(store))
        misses(address(web), address(db, 1))
        misses(address(store), address(web))
        machine.fail(at(address(web), "getent hosts store.back.internal"))

    with subtest("a network's names are its own, and the designer is not for machines"):
        def port(there, number):
            return at(address(web), f"timeout 3 bash -c \"exec 3<>/dev/tcp/{there}/{number}\"")
        gateway = {vm["name"]: address(vm).rsplit(".", 1)[0] + ".1" for vm in [web, store]}
        machine.succeed(port(gateway["web"], 53))
        machine.fail(port(gateway["store"], 53))
        machine.succeed(port("10.200.0.1", 18111))
        machine.fail(port("10.200.0.1", 18110))

    with subtest("without a network a machine is alone"):
        leases = "networkctl status uflosc0 | grep -oE '10\\.200\\.0\\.[0-9]+ \\(to' | cut -d' ' -f1 | sort -u"
        machine.wait_until_succeeds(f"test $({leases} | wc -l) = 2", timeout=60)
        first, second = machine.succeed(leases).split()
        for this, other in [(first, second), (second, first)]:
            machine.wait_until_succeeds(at(this, "true"), timeout=60)
            misses(this, other)
            misses(this, address(web))
            reaches(this, OUTSIDE)
        misses(address(web), first)

    with subtest("all reach the outside, by one way, and it reaches none"):
        for vm in [web, db, store]:
            reaches(address(vm), OUTSIDE)
        assert machine.succeed(at(address(db), "ip route show default | wc -l")).strip() == "1"
        outside.succeed(f"ip route add 10.0.0.0/8 via {HOST} dev eth1")
        for target in [address(web), address(store), first]:
            outside.fail(f"ping -c 2 -W 2 {target}")

    with subtest("QEMU cannot give itself another network"):
        file = "$(grep -l '\"web\"' /var/lib/uflosc-machines/*/machine.json)"
        machine.succeed(f"runuser -u uflosc-vm -- test -r {file}")
        machine.fail(f"runuser -u uflosc-vm -- test -w {file}")
        machine.fail(f"runuser -u uflosc-vm -- test -w $(dirname {file})")

    with subtest("another network is taken up at the next start; one nobody uses goes away"):
        store = api("PUT", f"/vms/{store['id']}", plan("store", [inside]))
        misses(address(web), address(store))
        power(False, store)
        power(True, store)
        machine.wait_until_succeeds(at(address(store), "true"), timeout=90)
        reaches(address(web), "store")
        assert machine.succeed("ls /sys/class/net | grep -c ^un-").strip() == "2"
        power(False, db)
        assert machine.succeed("ls /sys/class/net | grep -c ^un-").strip() == "1"
        reaches(address(web), "store")
        power(True, db)

    with subtest("addresses the host needs itself are refused, with the reason"):
        own = api("POST", "/networks", {"name": "own", "cidr": "192.168.1.0/24"})["id"]
        lost = api("POST", "/vms", plan("lost", [own]))
        api("PUT", f"/vms/{lost['id']}/power", {"on": True})
        retry(lambda _: "its host uses" in ((made(lost) or {}).get("problem") or ""), timeout_seconds=60)
        reaches(address(web), OUTSIDE)

    with subtest("after a restart of the host all is as before"):
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("multi-user.target")
        for vm in [web, db, store]:
            machine.wait_until_succeeds(at(address(vm), "true"), timeout=120)
        reaches(address(web), "db")
        misses(address(web), address(db, 1))
  '';
}
