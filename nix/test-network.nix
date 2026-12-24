# SPDX-License-Identifier: AGPL-3.0-or-later
# The networks of the plan on one host: machines reach each other by name in a network they share, and in no other way;
# all reach the outside, and the outside reaches none.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  # Sends a frame as it is, given in hexadecimal digits, from the first card.
  send = pkgs.writeScriptBin "send" ''
    #!${pkgs.python3Minimal}/bin/python3
    import glob, socket, sys
    card = socket.socket(socket.AF_PACKET, socket.SOCK_RAW)
    card.bind((sorted(glob.glob("/sys/class/net/e*"))[0].split("/")[-1], 0))
    card.send(bytes.fromhex(sys.argv[1].replace(":", "")).ljust(60, bytes(1)))
  '';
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
      images."test.nixos.small" = self.lib.guest system [ { environment.systemPackages = [ send ]; } ];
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

    with subtest("no machine passes for another"):
        def card(vm):
            return machine.succeed(at(address(vm), f"ip -o route get {address(web if vm is db else db)}")).split(" dev ")[1].split()[0]
        def own(source):
            return machine.succeed(at(source, "cat /sys/class/net/e*/address")).split()[0]
        def packed(number):
            return bytes(map(int, number.split("."))).hex()
        def send(source, *parts):
            machine.succeed(at(source, "send " + "".join(parts)))
        def learned(card):
            return card in machine.succeed("bridge fdb show")
        web_card, db_card, web_mac = card(web), card(db), own(address(web))
        db_v6 = machine.succeed(at(address(db), f"ip -6 -o address show dev {db_card} scope link")).split()[3].split("/")[0]

        # What of all this gets through; `n` is new each time, so that nothing remembered counts.
        def forged(n):
            through = set()
            other, taken, third = f"02:00:00:00:00:{n}", f"02:00:00:00:01:{n}", f"02:00:00:00:02:{n}"
            claimed, sender = f"10.10.0.{n}", f"10.10.0.{n + 1}"
            send(address(web), "ff:ff:ff:ff:ff:ff", other, "88b5")
            send(address(web), "01:80:c2:00:00:0e", taken, "88cc")
            send(first, "ff:ff:ff:ff:ff:ff", third, "88b5")
            through |= {name for name, card in [("card", other), ("card, to the bridge", taken), ("card, alone", third)] if learned(card)}
            ask = "0001080006040001"
            send(address(web), "ff:ff:ff:ff:ff:ff", web_mac, "0806", ask, web_mac, packed(claimed), "000000000000", packed(address(db)))
            send(address(web), "ff:ff:ff:ff:ff:ff", web_mac, "0806", ask, other, packed(address(web)), "000000000000", packed(address(db)))
            neighbours = machine.succeed(at(address(db), "ip neigh show"))
            through |= {name for name, there in [("ARP, address", f"{claimed} "), ("ARP, card", other)] if there in neighbours}
            # The host believed it too, and would not find the machine any more.
            machine.succeed("ip neigh flush all")
            machine.succeed(at(address(db), f"ip neigh replace {address(web)} lladdr {web_mac} dev {db_card}"))
            machine.succeed(at(address(db), f"ip neigh replace {sender} lladdr {web_mac} dev {db_card}"))
            machine.succeed(at(address(web), f"ip address add {sender}/32 dev {web_card}"))
            if machine.execute(at(address(web), f"ping -c 2 -W 2 -I {sender} {address(db)}"))[0] == 0:
                through.add("IPv4")
            machine.succeed(at(address(web), f"ip address del {sender}/32 dev {web_card}"))
            if machine.execute(at(address(web), f"ping -6 -c 2 -W 2 {db_v6}%{web_card}"))[0] == 0:
                through.add("IPv6")
            # They would stay for good, and hide what is forged next.
            for entry in [address(web), sender]:
                machine.succeed(at(address(db), f"ip neigh del {entry} dev {db_card}"))
            return through

        def nothing(n):
            through = forged(n)
            assert not through, through
            reaches(address(web), "db")

        nothing(60)
        machine.succeed("systemctl reload uflosc-guard")
        nothing(64)
        # Without the rules all of it works, so what is asked above is asked well. They come back for machines that run.
        machine.succeed("systemctl stop uflosc-guard")
        machine.succeed("for card in /sys/class/net/vm-*; do bridge link set dev $(basename $card) learning on; done")
        through = forged(68)
        assert len(through) == 7, through
        machine.succeed("systemctl start uflosc-guard")
        nothing(72)
        machine.succeed(at(address(web), f"networkctl renew {web_card}"))
        reaches(address(web), "db")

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
        assert machine.succeed("${pkgs.nftables}/bin/nft list map bridge uflosc cards | grep -o 'goto' | wc -l").strip() == "4"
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
        machine.wait_until_succeeds(at(first, "true"), timeout=120)
        nothing(76)
  '';
}
