# SPDX-License-Identifier: AGPL-3.0-or-later
# What the hypervisor and its installer need on a bare machine: drivers, firmware, the network by cable, SSH with keys.
{ lib, pkgs, ... }:

{
  system.stateVersion = "26.11";
  boot.kernelParams = [ (if pkgs.stdenv.hostPlatform.isAarch64 then "console=ttyAMA0" else "console=ttyS0") "console=tty0" ];
  boot.initrd.availableKernelModules = [ "nvme" "ahci" "xhci_pci" "ehci_pci" "usb_storage" "uas" "sd_mod" "virtio_pci" "virtio_blk" "virtio_scsi" ];
  hardware.enableRedistributableFirmware = true;
  hardware.cpu = lib.mkIf pkgs.stdenv.hostPlatform.isx86_64 { amd.updateMicrocode = true; intel.updateMicrocode = true; };

  networking = { useNetworkd = true; useDHCP = true; };
  services.openssh = {
    enable = true;
    settings = { PasswordAuthentication = false; KbdInteractiveAuthentication = false; PermitRootLogin = "prohibit-password"; };
  };
  # Many machines have no serial port, though Linux shows one: then there is nobody to ask for a login.
  systemd.services."serial-getty@".serviceConfig.ExecCondition = "${pkgs.coreutils}/bin/stty -F /dev/%I";
  # The screen says where to reach it.
  services.getty.helpLine = lib.mkForce "\\n at \\4";
}
