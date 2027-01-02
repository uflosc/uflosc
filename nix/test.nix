# SPDX-License-Identifier: AGPL-3.0-or-later
# One machine as a whole cloud: it founds itself, makes a virtual machine that was planned over the API, lets its owner in
# by SSH, keeps it running while the agent is replaced, and has it again after a restart of the host, with its data.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  # Counts its starts on its own disk and says so on its console, and what looks like an error of QEMU and of uflosc-host.
  counting = {
    systemd.services.count = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig = { Type = "oneshot"; StandardOutput = "journal+console"; };
      script = "echo x >> /var/lib/starts; echo \"START-NUMBER-$(wc -l < /var/lib/starts)\"; echo; echo qemu-system-x86_64: GUEST; echo Error: GUEST";
    };
  };
in
{
  name = "uflosc-hypervisor";

  nodes.machine = {
    imports = [ self.nixosModules.hypervisor ];
    networking.useNetworkd = true;
    virtualisation = { cores = 4; memorySize = 4096; diskSize = 12288; qemu.options = [ "-cpu host" ]; };
    environment.systemPackages = [ pkgs.jq ];
    uflosc.hypervisor = {
      enable = true;
      images."test.nixos.counting" = self.lib.guest system [ counting ];
    };
  };

  testScript = ''
    import json

    API = "http://127.0.0.1:18110/api/v1"

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = machine.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None

    def phase(wanted):
        def look(_):
            made = api("GET", "/cloud")["host_agents"][0]["machines"]
            if made and made[0]["problem"]:
                raise Exception(made[0]["problem"])
            return bool(made) and made[0]["phase"] == wanted
        return look

    def console(text):
        machine.wait_until_succeeds(f"journalctl -b -u 'uflosc-vm@*' --no-pager | grep -a {text}", timeout=90)

    machine.start()
    with subtest("the machine founds a cloud and is its host"):
        machine.wait_for_unit("multi-user.target")
        machine.wait_until_succeeds(f"curl -s {API}/cloud | jq -e '.host_agents[0].facts.recipes | length == 1'", timeout=60)
        cloud = api("GET", "/cloud")
        assert cloud["hosts"][0]["driver"] == "hypervisor", cloud
        assert "QEMU" in cloud["host_agents"][0]["facts"]["driver"], cloud

    with subtest("a planned machine is made and runs"):
        machine.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
        key = machine.succeed("cat /root/key.pub").strip()
        vm = api("POST", "/vms", {"name": "web", "system": "nixos", "arch": "${pkgs.stdenv.hostPlatform.parsed.cpu.name}",
            "cpus": 2, "memory_mib": 1024, "disk_gib": 4, "host": cloud["hosts"][0]["id"],
            "recipe": "test.nixos.counting", "networks": [], "ssh_keys": [key]})
        api("PUT", f"/vms/{vm['id']}/power", {"on": True})
        retry(phase("running"), timeout_seconds=90)
        console("START-NUMBER-1")

    def ssh(command):
        lease = "networkctl status uflosc0 | grep -oE '10\\.200\\.0\\.[0-9]+ \\(to' | cut -d' ' -f1 | head -1"
        return f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 root@$({lease}) '{command}'"

    with subtest("its owner gets in, and it has the size of the plan"):
        machine.wait_until_succeeds(ssh("true"), timeout=60)
        size = int(machine.succeed(ssh("df --output=size -BM / | tail -1")).strip().rstrip("M"))
        assert size > 3000, size
        assert machine.succeed(ssh("nproc")).strip() == "2"

    with subtest("it does not reach the designer, and QEMU sees no other machine"):
        machine.fail(ssh("curl -s -m 3 http://10.200.0.1:18110"))
        pid = machine.succeed("pgrep -f qemu-system").strip()
        machine.succeed("mkdir /var/lib/uflosc-machines/ff")
        assert "ff" not in machine.succeed(f"ls /proc/{pid}/root/var/lib/uflosc-machines").split()
        machine.succeed("rmdir /var/lib/uflosc-machines/ff")
        assert machine.succeed(f"ps -o user= -p {pid}").strip() == "uflosc-vm"

    with subtest("the agent and the management layer are replaced, the machine runs on"):
        machine.succeed("systemctl restart uflosc uflosc-host")
        machine.wait_until_succeeds(f"curl -s {API}/cloud | jq -e '.host_agents[0].machines[0].phase == \"running\"'", timeout=60)
        assert machine.succeed("pgrep -f qemu-system").strip() == pid

    with subtest("after a restart of the host it runs again, with its data"):
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("multi-user.target")
        console("START-NUMBER-2")
        machine.wait_until_succeeds(f"curl -s {API}/cloud | jq -e '.host_agents[0].machines[0].phase == \"running\"'", timeout=60)
        journal = machine.succeed("journalctl -b -1 -u 'uflosc-vm@*' --no-pager")
        assert "Powering off" in journal or "Power down" in journal or "Reached target" in journal, "it was cut off, not shut down"

    with subtest("it is stopped, and stays off"):
        api("PUT", f"/vms/{vm['id']}/power", {"on": False})
        retry(phase("stopped"), timeout_seconds=90)
        machine.fail("pgrep -f qemu-system")
        machine.fail("ls /var/lib/uflosc-machines/*/on")
        machine.fail("ip link show type tun | grep vm-")

    with subtest("why it does not start is what QEMU said, and it starts once that is mended"):
        def seen(what):
            return api("GET", "/cloud")["host_agents"][0]["machines"][0][what]

        def turn(on):
            api("PUT", f"/vms/{vm['id']}/power", {"on": on})
            retry(lambda _: seen("phase") == ("running" if on else "stopped") and seen("problem") is None, timeout_seconds=90)

        disk = machine.succeed("ls /var/lib/uflosc-machines/*/disk.qcow2").strip()
        machine.succeed(f"chmod 600 {disk}")
        api("PUT", f"/vms/{vm['id']}/power", {"on": True})
        retry(lambda _: seen("problem") is not None, timeout_seconds=90)
        said = seen("problem")
        assert said.startswith("QEMU: ") and "Permission denied" in said, said
        machine.succeed("ls /run/uflosc-vm/*.reason")
        turn(False)
        machine.succeed(f"chmod 660 {disk}")
        turn(True)
        machine.fail("ls /run/uflosc-vm/*.reason")

    with subtest("what the machine writes on its console is no reason, and one that ran leaves none"):
        console("START-NUMBER-3")
        written = "journalctl -b -u 'uflosc-vm@*' --no-pager -o cat"
        for like in ["qemu-system-x86_64: GUEST", "Error: GUEST"]:
            machine.wait_until_succeeds(f"{written} -t uflosc-console | grep -a '{like}'", timeout=30)
            machine.fail(f"{written} -t uflosc-host | grep -a '{like}'")
        machine.succeed("pkill -KILL -f qemu-system")
        machine.wait_until_fails("systemctl is-active 'uflosc-vm@*'", timeout=30)
        machine.fail("ls /run/uflosc-vm/*.reason")
        # As if it had failed to start after it had written that.
        unit = machine.succeed("systemctl list-units --all --plain --no-legend 'uflosc-vm@*' | cut -d' ' -f1").strip()
        invocation = machine.succeed(f"systemctl show -P InvocationID {unit}").strip()
        host = machine.succeed(f"systemctl cat {unit} | grep -o '/nix/store/[^ ]*/bin/uflosc-host' | head -1").strip()
        machine.succeed(f"INVOCATION_ID={invocation} {host} vm reason {unit.split('@')[1].split('.')[0]}")
        assert "GUEST" not in machine.succeed("cat /run/uflosc-vm/*.reason")
  '';
}
