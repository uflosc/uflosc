# SPDX-License-Identifier: AGPL-3.0-or-later
# A system of NixOS as a disk for UEFI. Neither a virtual machine nor a user namespace is needed to build it, so it can be
# built on any Linux: nixpkgs' images need KVM or, with systemd-repart, namespaces, which Ubuntu does not allow. The
# disk is as small as its content; at the first start the last partition grows to the size of the disk.
{ config, lib, pkgs, ... }:

let
  arch = pkgs.stdenv.hostPlatform.efiArch;
  inherit (config.system.boot.loader) ukiFile;
  efi = "${config.systemd.package}/lib/systemd/boot/efi/systemd-boot${arch}.efi";
  root = pkgs.callPackage "${pkgs.path}/nixos/lib/make-ext4-fs.nix" {
    storePaths = [ config.system.build.toplevel ];
    volumeLabel = "root";
  };
in
{
  boot.loader.grub.enable = false;
  boot.initrd.systemd.repart.enable = true;
  systemd.repart.partitions."20-root".Type = "root";
  fileSystems = {
    "/" = { device = "/dev/disk/by-partlabel/root"; fsType = "ext4"; autoResize = true; };
    "/boot" = { device = "/dev/disk/by-partlabel/esp"; fsType = "vfat"; options = [ "umask=0077" ]; };
  };
  # Nix learns at the first start what the disk brought along.
  boot.postBootCommands = ''
    if [ -f /nix-path-registration ]; then
      ${lib.getExe' config.nix.package "nix-store"} --load-db < /nix-path-registration && rm /nix-path-registration
      touch /etc/NIXOS
      ${lib.getExe' config.nix.package "nix-env"} -p /nix/var/nix/profiles/system --set /run/current-system
    fi
  '';

  # The folder the hypervisor expects of an image.
  system.build.uflosc-image =
    pkgs.runCommand "uflosc-image" { nativeBuildInputs = with pkgs; [ dosfstools e2fsprogs mtools qemu-utils util-linux ]; }
      ''
        truncate -s 512M esp
        mkfs.vfat -F 32 -n ESP --invariant esp
        mmd -i esp ::EFI ::EFI/BOOT ::EFI/Linux
        mcopy -i esp ${efi} ::EFI/BOOT/BOOT${lib.toUpper arch}.EFI
        mcopy -i esp ${config.system.build.uki}/${ukiFile} ::EFI/Linux/${ukiFile}

        # Room for what the system writes before its disk grows.
        cp --no-preserve=mode ${root} root
        truncate -s +256M root
        e2fsck -fy root || [ $? = 1 ]
        resize2fs root

        # In sectors of 512 bytes; the first and the last MiB are for the partition table.
        root=$(($(stat -c %s root) / 512))
        truncate -s $(((root + 2048 + 1048576 + 2048) * 512)) disk
        sfdisk disk <<TABLE
        label: gpt
        start=2048, size=1048576, type=uefi, name=esp
        start=1050624, size=$root, type=${if pkgs.stdenv.hostPlatform.isAarch64 then "B921B045-1DF0-41C3-AF44-4C6F280D3FAE" else "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709"}, name=root
        TABLE
        dd if=esp of=disk bs=1M seek=1 conv=notrunc,sparse
        dd if=root of=disk bs=1M seek=513 conv=notrunc,sparse

        mkdir $out
        qemu-img convert -f raw -O qcow2 -c disk $out/disk.qcow2
        echo '${builtins.toJSON { system = "nixos"; arch = pkgs.stdenv.hostPlatform.parsed.cpu.name; }}' > $out/image.json
      '';
}
