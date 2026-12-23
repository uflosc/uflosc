# SPDX-License-Identifier: AGPL-3.0-or-later
# The stick writes the hypervisor to the disk of a computer, but only when asked properly; the computer then starts from it
# without the stick and is a cloud.
{ self, pkgs }:

let
  system = pkgs.stdenv.hostPlatform.system;
  disk = import ./test-disk.nix { inherit pkgs; };
  server = self.lib.server system [ disk.instrumentation ];
  stick = self.lib.installerWith system server.config [ disk.instrumentation ];
in
{
  name = "uflosc-installer";
  nodes = { };

  testScript = disk.prelude + ''
    target = (f"id=d,file={disk('target.qcow2', '20G')}", "nvme,drive=d,serial=target,bootindex=2")
    small = (f"id=s,file={disk('small.qcow2', '1G')}", "virtio-blk-pci,drive=s")
    stick = (f"id=u,file={disk('stick.qcow2', '16G', '${stick}/disk.img', 'raw')}", "usb-storage,drive=u,bootindex=1")

    installer = computer("installer", [target, small, stick])
    installer.start()
    with subtest("the stick starts and shows the disks, but not itself"):
        installer.wait_for_unit("multi-user.target")
        installer.succeed("mkfs.ext4 -qFL precious /dev/nvme0n1")
        shown = installer.fail("uflosc-install")
        print(shown)
        assert "/dev/nvme0n1" in shown and "/dev/sda" not in shown, shown

    with subtest("it changes nothing unless told exactly what to erase"):
        for command in ["echo yes | uflosc-install /dev/nvme0n1", "uflosc-install /dev/nvme0n1 < /dev/null",
                "echo erase /dev/sda | uflosc-install /dev/sda", "echo erase /dev/vda | uflosc-install /dev/vda"]:
            print(installer.fail(f"{command} 2>&1"))
        installer.succeed("mount --mkdir /dev/nvme0n1 /mnt")
        installer.fail("echo erase /dev/nvme0n1 | uflosc-install /dev/nvme0n1")
        installer.succeed("umount /mnt; blkid /dev/nvme0n1 | grep precious")

    with subtest("it writes the disk"):
        print(installer.succeed("echo erase /dev/nvme0n1 | uflosc-install /dev/nvme0n1 2>&1 | tail -n 3"))
        installer.shutdown()

    machine = computer("machine", [target])
    machine.start()
    with subtest("the computer starts without the stick and is a cloud"):
        machine.wait_for_unit("multi-user.target")
        machine.succeed("uflosc-healthy")
        cloud = json.loads(machine.succeed(f"curl -s {API}/cloud"))
        assert cloud["hosts"][0]["driver"] == "hypervisor", cloud
        size = int(machine.succeed("df --output=size -BG / | tail -1").strip().rstrip("G"))
        assert size > 16, size
        assert machine.succeed("systemctl is-system-running").strip() == "running"
    machine.crash()
  '';
}
