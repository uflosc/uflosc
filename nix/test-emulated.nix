# SPDX-License-Identifier: AGPL-3.0-or-later
# The hypervisor on another architecture than the builder's, without such a computer: QEMU emulates one with its extension
# for virtualization, whose KVM then runs a virtual machine. Slow, and it says nothing about real boards.
{ self, pkgs, arch }:

let
  board = {
    # Its system comes from the cache of NixOS; the rest needs a builder for aarch64-linux.
    aarch64 = {
      modules = [ ];
      machine = "virt,virtualization=on,gic-version=3 -cpu neoverse-n1";
      code = "edk2-aarch64-code.fd";
      variables = "edk2-arm-vars.fd";
    };
    # Nobody has built NixOS for it, so all of it is built on the architecture of the builder.
    riscv64 = {
      modules = [ { nixpkgs.buildPlatform = pkgs.stdenv.hostPlatform.system; } ];
      machine = "virt,aia=aplic-imsic,aia-guests=3 -cpu max";
      code = "edk2-riscv-code.fd";
      variables = "edk2-riscv-vars.fd";
    };
  }.${arch};
  # A machine in an emulated one takes longer to find its disk than the 90 seconds of systemd.
  guest = self.lib.guest "${arch}-linux" (board.modules ++ [ { boot.kernelParams = [ "systemd.default_device_timeout_sec=900" ]; } ]);
  server = self.lib.server "${arch}-linux" (board.modules ++ [
    (pkgs.path + "/nixos/modules/testing/test-instrumentation.nix")
    { uflosc.hypervisor.images."uflosc.nixos.minimal" = guest; }
  ]);
  firmware = "${pkgs.qemu}/share/qemu";
in
{
  name = "uflosc-${arch}";

  nodes = { };

  testScript = ''
    import json
    import os
    import shutil
    import subprocess

    API = "http://127.0.0.1:18110/api/v1"

    disk, variables = os.path.abspath("${arch}.qcow2"), os.path.abspath("${arch}.fd")
    subprocess.run(["${pkgs.qemu}/bin/qemu-img", "create", "-q", "-f", "qcow2", "-F", "qcow2",
        "-b", "${server.config.system.build.uflosc-image}/disk.qcow2", disk, "16G"], check=True)
    shutil.copyfile("${firmware}/${board.variables}", variables)
    os.chmod(variables, 0o600)
    machine = create_machine(
        "${pkgs.qemu}/bin/qemu-system-${arch} -machine ${board.machine} -accel tcg,thread=multi -smp 6 -m 4096"
        " -netdev user,id=net0 -device virtio-net-pci,netdev=net0 -device virtio-rng-pci"
        " -drive if=pflash,format=raw,unit=0,readonly=on,file=${firmware}/${board.code}"
        f" -drive if=pflash,format=raw,unit=1,file={variables}"
        f" -drive if=none,id=disk,format=qcow2,file={disk} -device virtio-blk-pci,drive=disk,bootindex=0", name="${arch}")

    def api(method, path, body=None):
        data = f"-d '{json.dumps(body)}'" if body is not None else ""
        said = machine.succeed(f"curl -sS --fail-with-body -X {method} -H 'kernoid-csrf: 1' -H 'content-type: application/json' {data} {API}{path}")
        return json.loads(said) if said else None

    machine.start()
    with subtest("it starts from its disk, with KVM"):
        machine.wait_for_unit("multi-user.target", timeout=900)
        assert machine.succeed("uname -m").strip() == "${arch}"
        machine.succeed("test -c /dev/kvm")

    with subtest("it founds a cloud and is its host"):
        machine.wait_until_succeeds(f"curl -sSf {API}/cloud | grep host_agents", timeout=300)
        def founded(_):
            agents = api("GET", "/cloud")["host_agents"]
            return bool(agents) and bool(agents[0]["facts"]) and len(agents[0]["facts"]["recipes"]) == 1
        retry(founded, timeout_seconds=300)
        host = api("GET", "/cloud")["hosts"][0]
        assert (host["driver"], host["arch"]) == ("hypervisor", "${arch}"), host

    with subtest("a planned machine is made and runs"):
        machine.succeed("ssh-keygen -q -t ed25519 -N ''' -f /root/key")
        key = machine.succeed("cat /root/key.pub").strip()
        vm = api("POST", "/vms", {"name": "web", "system": "nixos", "arch": "${arch}", "cpus": 2, "memory_mib": 1024,
            "disk_gib": 4, "host": host["id"], "recipe": "uflosc.nixos.minimal", "networks": [], "ssh_keys": [key]})
        api("PUT", f"/vms/{vm['id']}/power", {"on": True})

        def running(_):
            made = api("GET", "/cloud")["host_agents"][0]["machines"]
            if made and made[0]["problem"]:
                raise Exception(made[0]["problem"])
            return bool(made) and made[0]["phase"] == "running"
        retry(running, timeout_seconds=600)

    # A login after a pause takes half a minute: systemd starts its manager for the user anew.
    with subtest("its owner gets in, and it has the name and the size of the plan"):
        lease = "networkctl status uflosc0 | grep -oE '10\\.200\\.0\\.[0-9]+ \\(to' | cut -d' ' -f1 | head -1"
        ssh = f"ssh -i /root/key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=30 root@$({lease})"
        machine.wait_until_succeeds(f"{ssh} true", timeout=1500)
        said = machine.succeed(f"{ssh} 'uname -m; hostname; nproc; systemd-detect-virt; df -BG --output=size / | tail -1'").split()
        assert said[:4] == ["${arch}", "web", "2", "kvm"] and int(said[4].rstrip("G")) >= 3, said

    # The driver switches off only the machines it made itself.
    machine.crash()
  '';
}
