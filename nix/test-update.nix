# SPDX-License-Identifier: AGPL-3.0-or-later
# A hypervisor changes to a new system while its virtual machine runs on; goes back by itself from one that does not work,
# at once or at the next start; and goes back when told to. The same with a login, without which nobody sees the cloud.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  disk = import ./test-disk.nix { inherit pkgs; };
  server = modules: (self.lib.server system ([ disk.instrumentation ] ++ modules)).config.system.build;
  toplevel = module: (server [ module ]).toplevel;
  next = toplevel { systemd.services = lib.genAttrs [ "uflosc" "uflosc-host" "uflosc-vm@" ] (_: { environment.NEXT = "1"; }); };
  broken = toplevel { systemd.services.uflosc-host.serviceConfig.ExecStart = lib.mkForce "${pkgs.coreutils}/bin/false"; };
  # Works when it is tried, but not when the machine starts with it.
  stuck = toplevel {
    systemd.services.uflosc-healthy.serviceConfig.ExecStart = lib.mkForce "${pkgs.coreutils}/bin/false";
    boot.loader.systemd-boot.bootCounting.tries = 1;
  };
  # The designer wants a login. Nobody signs in here, so the provider does not have to be there.
  login.uflosc.hypervisor.login = {
    issuer = "http://127.0.0.1:1";
    clientId = "uflosc";
    clientSecretFile = "/var/lib/secrets/uflosc";
    allowPrivate = true;
  };
  closed = toplevel login;
  closedNext = toplevel { imports = [ login ]; systemd.services.uflosc-host.environment.NEXT = "2"; };
  # Everything starts, but the management layer answers nobody: only uflosc-healthy can tell.
  silent = toplevel {
    imports = [ login ];
    systemd.services.uflosc.serviceConfig = { ExecStart = lib.mkForce "${pkgs.coreutils}/bin/sleep infinity"; ExecStartPost = lib.mkForce [ ]; };
  };
  # As 0.3.0: its agent does not note who answered it.
  older = toplevel { imports = [ login ]; systemd.services.uflosc-host.serviceConfig.RuntimeDirectory = lib.mkForce [ ]; };
  first = server [ { system.extraDependencies = [ next broken stuck closed closedNext silent older ]; } ];
  inherit (pkgs) lib;
in
{
  name = "uflosc-update";
  nodes = { };

  testScript = disk.prelude + ''
    machine = computer("machine", [(f"id=d,file={disk('disk.qcow2', '24G', '${first.uflosc-image}/disk.qcow2')}", "virtio-blk-pci,drive=d")])

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = machine.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None

    def runs(system):
        now = machine.succeed("readlink -f /run/current-system").strip()
        assert now == system, now

    def running(_):
        made = api("GET", "/cloud")["host_agents"][0]["machines"]
        return bool(made) and made[0]["phase"] == "running"

    def qemu():
        return machine.succeed("pgrep -f qemu-system").strip()

    machine.start()
    with subtest("it starts, and a virtual machine runs"):
        machine.wait_for_unit("multi-user.target")
        machine.succeed("uflosc-healthy")
        vm = api("POST", "/vms", {"name": "web", "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "cpus": 1, "memory_mib": 512, "disk_gib": 4, "host": api("GET", "/cloud")["hosts"][0]["id"],
            "recipe": "uflosc.nixos.minimal", "networks": [], "ssh_keys": []})
        api("PUT", f"/vms/{vm['id']}/power", {"on": True})
        retry(running, timeout_seconds=90)
        pid = qemu()

    with subtest("the agent on this host never starts before its invite is there"):
        for _ in range(10):
            machine.succeed("systemctl stop uflosc-host uflosc; rm -f /var/lib/uflosc/invite; systemctl reset-failed uflosc-host uflosc")
            machine.succeed("systemctl start uflosc-host && systemctl is-active uflosc")
        machine.succeed("uflosc-healthy")
        assert qemu() == pid

    with subtest("it changes to a new system, the virtual machine runs on"):
        # As from a system that did not leave its agent an invite in a file yet.
        machine.succeed("rm /var/lib/uflosc/invite")
        print(machine.succeed("uflosc-update ${next} 2>&1"))
        runs("${next}")
        machine.succeed("systemctl show -P Environment uflosc-host | grep NEXT=1")
        assert qemu() == pid

    with subtest("it goes back from one that does not work"):
        print(machine.fail("UFLOSC_HEALTHY_WITHIN=20 uflosc-update ${broken} 2>&1"))
        runs("${next}")
        machine.succeed("uflosc-healthy")
        assert qemu() == pid

    with subtest("it refuses what is no hypervisor"):
        machine.fail("uflosc-update ${pkgs.coreutils}")

    with subtest("it starts with the new system, which passes its trial"):
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("systemd-bless-boot.service")
        runs("${next}")

    with subtest("it gives up a system that does not start well, by itself"):
        machine.succeed("uflosc-update ${stuck}")
        runs("${stuck}")
        machine.shutdown()
        machine.start()
        # The computer of this test ends where a real one restarts.
        machine.wait_for_shutdown()
        machine.start()
        machine.wait_for_unit("multi-user.target")
        runs("${next}")
        machine.succeed("uflosc-healthy")
        retry(running, timeout_seconds=90)

    with subtest("it goes back when told to"):
        pid = qemu()
        machine.succeed("uflosc-update back")
        runs("${first.toplevel}")
        assert qemu() == pid
        print(machine.succeed("uflosc-update; ls /boot/loader/entries; df -h /boot"))

    def asks_for_a_login():
        status = machine.succeed(f"curl -s -o /dev/null -w '%{{http_code}}' {API}/cloud")
        assert status == "401", status

    with subtest("it changes to a system with a login, and from there to the next"):
        machine.succeed("mkdir -p /var/lib/secrets", "(umask 077; echo secret > /var/lib/secrets/uflosc)")
        print(machine.succeed("uflosc-update ${closed} 2>&1"))
        runs("${closed}")
        asks_for_a_login()
        print(machine.succeed("uflosc-update ${closedNext} 2>&1"))
        runs("${closedNext}")
        asks_for_a_login()
        assert qemu() == pid

    with subtest("with a login, it goes back from one whose management layer does not answer"):
        print(machine.fail("UFLOSC_HEALTHY_WITHIN=20 uflosc-update ${silent} 2>&1"))
        runs("${closedNext}")
        machine.succeed("uflosc-healthy")
        asks_for_a_login()
        assert qemu() == pid

    with subtest("with a login, it starts with the new system, which passes its trial"):
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("systemd-bless-boot.service")
        runs("${closedNext}")
        machine.wait_until_succeeds("pgrep -f qemu-system", timeout=90)
        pid = qemu()

    with subtest("with a login, it changes to a system from before, whose agent notes nothing"):
        print(machine.succeed("uflosc-update ${older} 2>&1"))
        runs("${older}")
        machine.fail("test -e /run/uflosc-host")
        asks_for_a_login()
        assert qemu() == pid
    machine.crash()
  '';
}
