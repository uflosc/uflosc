# SPDX-License-Identifier: AGPL-3.0-or-later
# For tests of whole disks: a computer with UEFI, and the start of a script for the test driver.
{ pkgs }:

let
  qemu = (import (pkgs.path + "/nixos/lib/qemu-common.nix") { inherit (pkgs) lib stdenv; }).qemuBinary pkgs.qemu_test;
in
{
  # Lets the test driver in.
  instrumentation = pkgs.path + "/nixos/modules/testing/test-instrumentation.nix";

  prelude = ''
    import json
    import os
    import shutil
    import subprocess

    API = "http://127.0.0.1:18110/api/v1"

    def disk(name, size, image=None, form="qcow2"):
        """A disk for a test, which may begin as an image."""
        path = os.path.abspath(name)
        backing = ["-b", image, "-F", form] if image else []
        subprocess.run(["${pkgs.qemu_test}/bin/qemu-img", "create", "-q", "-f", "qcow2", *backing, path, size], check=True)
        return path

    def computer(name, drives):
        """A computer that remembers its firmware's settings. Drives: options of -drive and of -device."""
        variables = os.path.abspath(f"{name}.fd")
        shutil.copyfile("${pkgs.OVMF.variables}", variables)
        flags = "".join(f" -drive if=none,format=qcow2,{drive} -device {device}" for drive, device in drives)
        return create_machine(
            "${qemu} -cpu host -smp 4 -m 4096 -netdev user,id=net0 -device virtio-net-pci,netdev=net0 -device qemu-xhci"
            " -drive if=pflash,format=raw,unit=0,readonly=on,file=${pkgs.OVMF.firmware}"
            f" -drive if=pflash,format=raw,unit=1,file={variables}{flags}", name=name)
  '';
}
