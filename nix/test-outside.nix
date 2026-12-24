# SPDX-License-Identifier: AGPL-3.0-or-later
# What machines reach outside the cloud: everything, the internet only, or nothing, as their network says. `outside` is both
# somebody in the network of the host and, at another address, somebody on the internet.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  inherit (import ./test-talk.nix { inherit pkgs; }) listen talk;
  internet = "9.9.9.9";
in
{
  name = "uflosc-outside";

  nodes.outside = {
    networking.interfaces.eth1.ipv4.addresses = [ { address = internet; prefixLength = 32; } ];
    networking.firewall = { allowedTCPPorts = [ 53 5432 ]; allowedUDPPorts = [ 53 ]; };
    services.dnsmasq = {
      enable = true;
      resolveLocalQueries = false;
      # A name the real internet does not have. All else it says does not exist: were it refused, machines would ask again for
      # 20 seconds.
      settings = { no-resolv = true; address = "/#/"; host-record = "www.outside.test,${internet}"; log-queries = true; };
    };
    systemd.services.listen = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${listen}/bin/listen 5432";
    };
  };
  nodes.machine = { nodes, lib, ... }: {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    networking.nameservers = lib.mkForce [ nodes.outside.networking.primaryIPAddress ];
    # For every name, or the one of the real internet is asked too, and whoever answers first is believed.
    services.resolved.settings.Resolve.Domains = [ "~." ];
    services.openssh.enable = true;
    virtualisation = { cores = 4; memorySize = 5120; diskSize = 16384; qemu.options = [ "-cpu host" ]; };
    uflosc.hypervisor = {
      enable = true;
      images."test.nixos.small" = self.lib.guest system [ {
        environment.systemPackages = [ talk ];
        networking.firewall.allowedTCPPorts = [ 5432 ];
        systemd.services.listen = {
          wantedBy = [ "multi-user.target" ];
          serviceConfig.ExecStart = "${listen}/bin/listen 5432";
        };
      } ];
    };
  };

  testScript = { nodes, ... }: ''
    import json

    API = "http://127.0.0.1:18110/api/v1"
    HOME = "${nodes.outside.networking.primaryIPAddress}"
    HOST = "${nodes.machine.networking.primaryIPAddress}"
    INTERNET = "${internet}"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = machine.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} '{API}{path}'")
        return json.loads(said) if said else None

    def power(on, *vms):
        for vm in vms:
            api("PUT", f"/vms/{vm['id']}/power", {"on": on})
        for vm in vms:
            def there(_):
                is_ = next((m for m in api("GET", "/cloud")["host_agents"][0]["machines"] if m["id"] == vm["id"]), None)
                if is_ and is_["problem"]:
                    raise Exception(is_["problem"])
                return bool(is_) and is_["phase"] == ("running" if on else "stopped")
            retry(there, timeout_seconds=120)

    def address(vm, n=0):
        return vm["interfaces"][n]["address"]

    # The host reaches every machine, whatever its network lets out.
    def at(vm, command):
        return f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 root@{address(vm)} '{command}'"

    def can(source, target, service):
        kind, _, port = service.partition("/")
        opened = f"timeout 3 bash -c \"exec 3<>/dev/tcp/{target}/{port}\""
        return machine.execute(at(source, opened if port else f"ping -c 1 -W 2 {target}"))[0] == 0

    def in_force():
        retry(lambda _: api("GET", "/cloud")["host_agents"][0]["ruled"] is True, timeout_seconds=60)

    def lets_out(network, outside):
        api("PUT", f"/networks/{network['id']}", {"name": network["name"], "outside": outside})
        in_force()

    # What each machine reaches: somebody at home, the host itself there, and the internet. The plan says the same.
    def reached(ask_plan=True):
        all_ = {}
        for vm in vms:
            machine.succeed(at(vm, "true"))
            found = set()
            for where, target, services in [("home", HOME, ["ping", "tcp/5432"]), ("host", HOST, ["ping", "tcp/22"]), ("internet", INTERNET, ["ping", "tcp/5432"])]:
                got = {can(vm, target, service) for service in services}
                assert len(got) == 1, (vm["name"], where, "not the same for all services")
                if ask_plan:
                    planned = api("GET", f"/reach?from={vm['id']}&to={target}&service=ping")["allowed"]
                    assert got == {planned}, f"{vm['name']} -> {where}: {got}, planned {planned}"
                if got == {True}:
                    found.add(where)
            all_[vm["name"]] = found
        return all_

    # What a network has of its host, whatever it lets out: its names and its address, and the management layer for agents.
    def served(vm):
        gateway = address(vm).rsplit(".", 1)[0] + ".1"
        assert can(vm, gateway, "ping") and can(vm, gateway, "tcp/53") and can(vm, "10.200.0.1", "tcp/18111"), vm["name"]
        assert not can(vm, gateway, "tcp/22") or vm is free, vm["name"]
        machine.succeed(at(vm, f"getent hosts {vm['name']}"))
        machine.succeed(at(vm, "networkctl renew $(ls /sys/class/net | grep ^e | head -1)"))

    ALL, SOME, NONE = {"home", "host", "internet"}, {"internet"}, set()

    start_all()
    machine.wait_for_unit("multi-user.target")
    outside.wait_for_unit("multi-user.target")
    outside.wait_for_unit("listen")
    machine.succeed(f"ip route replace {INTERNET} via {HOME}")
    machine.wait_until_succeeds(f"curl -s {API}/cloud | grep -q test.nixos.small", timeout=60)
    machine.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
    key = machine.succeed("cat /root/key.pub").strip()
    host = api("GET", "/cloud")["hosts"][0]["id"]
    # One says nothing about it.
    everywhere, usual, shut = [api("POST", "/networks", {"name": name, **said})
        for name, said in [("everywhere", {"outside": "all"}), ("usual", {}), ("shut", {"outside": "nothing"})]]
    assert usual["outside"] == "internet"

    with subtest("a network says what its machines reach outside, and nothing gets past it"):
        free, web, db, both = vms = [api("POST", "/vms", {"name": name, "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "cpus": 1, "memory_mib": 512, "disk_gib": 3, "host": host, "recipe": "test.nixos.small", "networks": [n["id"] for n in networks], "ssh_keys": [key]})
            for name, networks in [("free", [everywhere]), ("web", [usual]), ("db", [shut]), ("both", [shut, everywhere])]]
        power(True, *vms)
        for vm in vms:
            machine.wait_until_succeeds(at(vm, "systemctl is-active listen"), timeout=90)
        assert reached() == {"free": ALL, "web": SOME, "db": NONE, "both": NONE}, reached()
        # Not through its other network either.
        gateway = address(both, 1).rsplit(".", 1)[0] + ".1"
        machine.succeed(at(both, f"ip route add {INTERNET} via {gateway}"))
        assert f"via {gateway}" in machine.succeed(at(both, f"ip route get {INTERNET}"))
        assert not can(both, INTERNET, "tcp/5432")
        machine.succeed(at(both, f"ip route del {INTERNET}"))

    with subtest("names of the outside are for those that get there"):
        # The last asks its second network too, which leads there: a name is all it gets.
        for vm in [free, web, both]:
            machine.wait_until_succeeds(at(vm, "getent hosts www.outside.test"), timeout=20)
        machine.fail(at(db, "getent hosts www.outside.test"))

    with subtest("names of the cloud are not asked for outside, also those of networks out of reach"):
        machine.fail(at(free, "getent hosts web.usual.internal"))
        machine.fail(at(free, "getent hosts nobody.nowhere.internal"))
        outside.succeed("journalctl -u dnsmasq | grep -q www.outside.test")
        outside.fail("journalctl -u dnsmasq | grep -F .internal")

    with subtest("its network and the management layer a machine always has"):
        for vm in vms:
            served(vm)
        assert can(db, address(both), "tcp/5432")

    with subtest("rules between networks have nothing to do with it"):
        assert not can(db, address(web), "tcp/5432")
        rule = api("POST", "/rules", {"from": {"kind": "vm", "id": db["id"]}, "to": {"kind": "vm", "id": web["id"]},
            "services": [{"kind": "tcp", "from": 5432, "to": 5432}], "note": ""})
        in_force()
        assert can(db, "web.usual.internal", "tcp/5432") and not can(web, address(db), "tcp/5432")

    with subtest("a change counts at once: what may no longer go ends, and the rest goes on"):
        # `talk` gives up when nothing comes back for three seconds.
        for name, target in [("home", HOME), ("internet", INTERNET)]:
            machine.succeed(at(free, f"systemd-run --unit hold-{name} talk {target} 5432 on"))
        lets_out(everywhere, "internet")
        machine.sleep(5)
        machine.fail(at(free, "systemctl is-active hold-home"))
        machine.succeed(at(free, "systemctl is-active hold-internet"))
        assert reached() == {"free": SOME, "web": SOME, "db": NONE, "both": NONE}
        lets_out(everywhere, "nothing")
        lets_out(shut, "all")
        machine.wait_until_fails(at(free, "systemctl is-active hold-internet"), timeout=20)
        assert reached() == {"free": NONE, "web": SOME, "db": ALL, "both": ALL}
        machine.wait_until_succeeds(at(db, "getent hosts www.outside.test"), timeout=20)
        machine.wait_until_fails(at(free, "getent hosts www.outside.test"), timeout=20)
        lets_out(shut, "nothing")
        lets_out(everywhere, "all")

    with subtest("loading the firewall again changes nothing"):
        machine.succeed("systemctl reload uflosc-guard && systemctl restart uflosc-link")
        assert reached() == {"free": ALL, "web": SOME, "db": NONE, "both": NONE}

    with subtest("after a restart of the host it is the same, without the management layer too"):
        machine.succeed("systemctl stop uflosc && mv /var/lib/uflosc /var/lib/uflosc.before")
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("multi-user.target")
        machine.succeed(f"ip route replace {INTERNET} via {HOME}")
        for vm in vms:
            machine.wait_until_succeeds(at(vm, "systemctl is-active listen"), timeout=120)
        assert reached(ask_plan=False) == {"free": ALL, "web": SOME, "db": NONE, "both": NONE}
        assert can(db, "web.usual.internal", "tcp/5432")
        machine.fail(at(db, "getent hosts www.outside.test"))
  '';
}
