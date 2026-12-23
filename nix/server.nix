# SPDX-License-Identifier: AGPL-3.0-or-later
# A whole cloud on one disk: NixOS as the hypervisor, with the management layer. Who may in, a module of one's own says
# (`users.users.root.openssh.authorizedKeys.keys`); there is no password. The installer for a bare machine is OPEN.
{ guest, lib, pkgs, ... }:

{
  system.stateVersion = "26.11";
  boot.kernelParams = [ (if pkgs.stdenv.hostPlatform.isAarch64 then "console=ttyAMA0" else "console=ttyS0") "console=tty0" ];
  boot.initrd.availableKernelModules = [ "nvme" "ahci" "xhci_pci" "usb_storage" "sd_mod" "virtio_pci" "virtio_blk" ];
  hardware.enableRedistributableFirmware = true;

  networking = { hostName = lib.mkDefault "uflosc"; useNetworkd = true; useDHCP = true; };
  services.openssh = {
    enable = true;
    settings = { PasswordAuthentication = false; KbdInteractiveAuthentication = false; PermitRootLogin = "prohibit-password"; };
  };

  uflosc.hypervisor = {
    enable = true;
    images."uflosc.nixos.minimal" = lib.mkDefault (guest pkgs.stdenv.hostPlatform.system [ ]);
  };
}
