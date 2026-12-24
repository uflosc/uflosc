# SPDX-License-Identifier: AGPL-3.0-or-later
# A closed network: its machines reach each other only where a rule allows it. It is closed and opened while they run, and what
# is allowed goes on.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  inherit (import ./test-talk.nix { inherit pkgs; }) listen talk;
in
{
  name = "uflosc-closed";

  nodes.outside = { };
  nodes.machine = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    virtualisation = { cores = 4; memorySize = 5120; diskSize = 16384; qemu.options = [ "-cpu host" ]; };
    uflosc.hypervisor = {
      enable = true;
      images."test.nixos.small" = self.lib.guest system [ {
        environment.systemPackages = [ listen talk pkgs.iputils ];
        networking.firewall.allowedTCPPorts = [ 5432 5433 ];
        systemd.services = pkgs.lib.genAttrs [ "listen-5432" "listen-5433" ] (name: {
          wantedBy = [ "multi-user.target" ];
          serviceConfig.ExecStart = "${listen}/bin/listen ${pkgs.lib.removePrefix "listen-" name}";
        });
      } ];
    };
  };

  testScript = { nodes, ... }: ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    OUTSIDE = "${nodes.outside.networking.primaryIPAddress}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = machine.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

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

    def address(vm, network=None):
        return next(at["address"] for at in vm["interfaces"] if at["network"] == (network or inside["id"]))

    # The host reaches every machine, whatever is closed.
    def at(vm, command):
        return f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 -o ServerAliveInterval=5 root@{address(vm)} '{command}'"

    def can(source, target, service):
        kind, _, port = service.partition("/")
        ask = f"talk {target} {port}" if port else f"ping -c 1 -W 2 {target}"
        return machine.execute(at(source, ask))[0] == 0

    def in_force():
        retry(lambda _: api("GET", "/cloud")["host_agents"][0]["ruled"] is True, timeout_seconds=60)

    def close(closed):
        api("PUT", f"/networks/{inside['id']}", {"name": "inside", "cidr": inside["cidr"], "closed": closed})
        in_force()

    # Every machine asks every other for everything, and what comes of it is what the plan says.
    def as_planned():
        reached = set()
        for source in vms:
            machine.succeed(at(source, "true"))
            for target in vms:
                for service in ["ping", "tcp/5432", "tcp/5433"]:
                    if source is not target:
                        planned = api("GET", f"/reach?from={source['id']}&to={target['id']}&service={service}")["allowed"]
                        got = can(source, address(target), service)
                        assert got == planned, f"{source['name']} -> {target['name']}, {service}: {got}, planned {planned}"
                        if got:
                            reached.add((source["name"], target["name"], service))
        return reached

    # Each card of the closed network reaches the host only, and all it sends is turned to the card the bridge has now.
    def shielded():
        bridge = machine.succeed(f"ip -o -4 address show | grep -F ' {address(web).rsplit('.', 1)[0]}.1/'").split()[1]
        cards = machine.succeed(f"ls /sys/class/net/{bridge}/brif").split()
        mac = machine.succeed(f"cat /sys/class/net/{bridge}/address").strip()
        assert len(cards) == 3, cards
        for card in cards:
            machine.succeed(f"grep -qx 1 /sys/class/net/{card}/brport/isolated")
            machine.succeed(f"${pkgs.nftables}/bin/nft list chain bridge uflosc {card} | grep -qF 'ether daddr set {mac}'")

    def rule(source, target, *services):
        return api("POST", "/rules", {"from": source, "to": target, "services": list(services), "note": ""})

    def one(vm):
        return {"kind": "vm", "id": vm["id"]}

    start_all()
    machine.wait_for_unit("multi-user.target")
    outside.wait_for_unit("multi-user.target")
    machine.wait_until_succeeds(f"curl -s {API}/cloud | grep -q test.nixos.small", timeout=60)
    machine.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
    key = machine.succeed("cat /root/key.pub").strip()
    host = api("GET", "/cloud")["hosts"][0]["id"]
    inside, back = [api("POST", "/networks", {"name": name, "cidr": None, "outside": "all"}) for name in ["inside", "back"]]
    postgres = {"kind": "tcp", "from": 5432, "to": 5432}

    with subtest("an open network needs no rules"):
        # The first network of the last is another one.
        web, db, other = vms = [api("POST", "/vms", {"name": name, "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "cpus": 1, "memory_mib": 512, "disk_gib": 3, "host": host, "recipe": "test.nixos.small", "networks": networks, "ssh_keys": [key]})
            for name, networks in [("web", [inside["id"]]), ("db", [inside["id"]]), ("other", [back["id"], inside["id"]])]]
        power(True, *vms)
        for vm in vms:
            machine.wait_until_succeeds(at(vm, "systemctl is-active listen-5432 listen-5433"), timeout=90)
        assert len(as_planned()) == 18

    with subtest("closed while they run, only what a rule allows goes on, without a pause"):
        rule(one(web), one(db), postgres)
        rule(one(db), one(other), postgres)
        in_force()
        # `talk` gives up when nothing comes back for three seconds.
        machine.succeed(at(web, "systemd-run --unit hold-db talk db 5432 on"))
        machine.succeed(at(web, "systemd-run --unit hold-other talk other 5432 on"))
        close(True)
        shielded()
        assert as_planned() == {("web", "db", "tcp/5432"), ("db", "other", "tcp/5432")}
        machine.succeed(at(web, "systemctl is-active hold-db"))
        machine.fail(at(web, "systemctl is-active hold-other"))
        assert can(web, "db", "tcp/5432") and can(db, "other.inside.internal", "tcp/5432")

    with subtest("not on the direct way either"):
        # Who asks for the card of another is told that of the host, and nobody else hears the question.
        mac = machine.succeed(at(other, "cat /sys/class/net/e*/address")).split()
        card = machine.succeed(at(web, f"ip -o route get {address(other)}")).split(" dev ")[1].split()[0]
        for vm in vms:
            machine.succeed(at(vm, "ip neigh flush all"))
        machine.execute(at(web, f"arping -c 2 -w 3 -I {card} {address(other)}"))
        machine.execute(at(web, f"ping -c 1 -W 1 {address(other)}"))
        known = machine.succeed(at(web, f"ip neigh show {address(other)}"))
        assert not any(card in known for card in mac), known
        assert address(web) not in machine.succeed(at(other, "ip neigh show"))
        # One that puts it in by hand gets no further.
        for theirs in mac:
            machine.succeed(at(web, f"ip neigh replace {address(other)} lladdr {theirs} dev {card}"))
            assert not can(web, address(other), "ping") and not can(web, address(other), "tcp/5432")
        machine.succeed(at(web, f"ip neigh del {address(other)} dev {card}"))

    with subtest("a rule for the whole network, and all still reach the outside"):
        ping = rule({"kind": "network", "id": inside["id"]}, {"kind": "network", "id": inside["id"]}, {"kind": "ping"})
        in_force()
        assert len(as_planned()) == 8
        for vm in vms:
            assert can(vm, OUTSIDE, "ping")
        api("DELETE", f"/rules/{ping['id']}")
        in_force()

    with subtest("a machine that starts in a closed network is in it like the others"):
        power(False, db)
        power(True, db)
        machine.wait_until_succeeds(at(db, "systemctl is-active listen-5432"), timeout=90)
        shielded()
        assert len(as_planned()) == 2
        machine.succeed(at(db, "networkctl renew $(ls /sys/class/net | grep ^e)"))
        machine.sleep(3)
        assert can(web, "db", "tcp/5432")

    with subtest("opened again, all reach each other at once, and what goes on goes on"):
        machine.succeed(at(web, "systemctl reset-failed; systemd-run --unit hold-again talk db 5432 on"))
        close(False)
        assert len(as_planned()) == 18
        machine.succeed(at(web, "systemctl is-active hold-again"))

    with subtest("after a restart of the host it is still closed, without the management layer too"):
        close(True)
        machine.succeed("systemctl stop uflosc && mv /var/lib/uflosc /var/lib/uflosc.before")
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("multi-user.target")
        for vm in vms:
            machine.wait_until_succeeds(at(vm, "systemctl is-active listen-5432 listen-5433"), timeout=120)
        shielded()
        machine.fail("runuser -u uflosc-vm -- cat /var/lib/uflosc-networks/rules")
        for source, target, service, goes in [(web, db, "tcp/5432", True), (db, other, "tcp/5432", True), (web, db, "ping", False),
                (web, other, "tcp/5432", False), (db, web, "tcp/5432", False), (other, web, "ping", False)]:
            assert can(source, address(target), service) == goes, (source["name"], target["name"], service)
  '';
}
