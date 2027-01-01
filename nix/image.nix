# SPDX-License-Identifier: AGPL-3.0-or-later
# A system of NixOS as a disk for UEFI. Neither a virtual machine nor a user namespace is needed to build it, so it can be
# built on any Linux: nixpkgs' images need KVM or, with systemd-repart, namespaces, which Ubuntu does not allow. The
# disk is as small as its content; at the first start the last partition grows to the size of the disk.
{ config, lib, pkgs, ... }:

let
  arch = pkgs.stdenv.hostPlatform.efiArch;
  cfg = config.uflosc.image;
  esp = "${cfg.label}-esp";
  # The types of a root partition by architecture, by which systemd finds it to let it grow (UAPI.2).
  rootTypes = {
    x64 = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
    aa64 = "B921B045-1DF0-41C3-AF44-4C6F280D3FAE";
    riscv64 = "72EC70A6-CF74-40E6-BD49-4BDA08E8F224";
  };
  efi = "${config.systemd.package}/lib/systemd/boot/efi/systemd-boot${arch}.efi";
  inherit (config.system.build) toplevel;
  root = pkgs.callPackage (pkgs.path + "/nixos/lib/make-ext4-fs.nix") {
    storePaths = [ toplevel ];
    volumeLabel = cfg.label;
  };
in
{
  options.uflosc.image = {
    label = lib.mkOption {
      type = lib.types.str;
      default = "root";
      description = "The name of the partition of the system. Two disks in one machine need different ones.";
    };
    espMiB = lib.mkOption {
      type = lib.types.ints.positive;
      default = 512;
      description = "The size of the partition the machine starts from, which holds the kernels of all its systems.";
    };
    format = lib.mkOption {
      type = lib.types.enum [ "qcow2" "raw" ];
      default = "qcow2";
      description = "qcow2 for a virtual machine, raw for a stick.";
    };
  };

  config = {
    boot.loader.grub.enable = false;
    boot.loader.systemd-boot.enable = true;
    boot.initrd.systemd.repart.enable = true;
    systemd.repart.partitions."20-root".Type = "root";
    fileSystems = {
      "/" = { device = "/dev/disk/by-partlabel/${cfg.label}"; fsType = "ext4"; autoResize = true; };
      "/boot" = { device = "/dev/disk/by-partlabel/${esp}"; fsType = "vfat"; options = [ "umask=0077" ]; };
    };
    # Nix learns at the first start what the disk brought along.
    boot.postBootCommands = ''
      if [ -f /nix-path-registration ]; then
        ${lib.getExe' config.nix.package "nix-store"} --load-db < /nix-path-registration && rm /nix-path-registration
        touch /etc/NIXOS
        ${lib.getExe' config.nix.package "nix-env"} -p /nix/var/nix/profiles/system --set /run/current-system
      fi
    '';

    # A folder with the disk; for a virtual machine it is what the hypervisor expects of an image.
    system.build.uflosc-image =
      pkgs.runCommand "uflosc-image" { nativeBuildInputs = with pkgs.buildPackages; [ dosfstools e2fsprogs mtools qemu-utils util-linux ]; }
        ''
          # The first entry of the boot loader, written as systemd-boot-builder.py of nixpkgs does, which replaces it with
          # its own at the first update.
          named() { file=$(readlink -f "$1"); echo "''${file:11}" | tr / - ; }
          kernel=$(named ${toplevel}/kernel).efi
          initrd=$(named ${toplevel}/initrd).efi
          cat > entry <<ENTRY
          title NixOS
          version Generation 1
          linux /EFI/nixos/$kernel
          initrd /EFI/nixos/$initrd
          options init=${toplevel}/init $(cat ${toplevel}/kernel-params)
          sort-key nixos
          ENTRY
          printf 'timeout ${toString config.boot.loader.timeout}\ndefault nixos-*\neditor 0\n' > loader

          truncate -s ${toString cfg.espMiB}M esp
          mkfs.vfat -F 32 -n ESP --invariant esp
          mmd -i esp ::EFI ::EFI/BOOT ::EFI/systemd ::EFI/nixos ::loader ::loader/entries
          mcopy -i esp ${efi} ::EFI/BOOT/BOOT${lib.toUpper arch}.EFI
          mcopy -i esp ${efi} ::EFI/systemd/systemd-boot${arch}.efi
          mcopy -i esp ${toplevel}/kernel "::EFI/nixos/$kernel"
          mcopy -i esp ${toplevel}/initrd "::EFI/nixos/$initrd"
          mcopy -i esp loader ::loader/loader.conf
          mcopy -i esp entry ::loader/entries/nixos-image.conf

          # Room for what the system writes before its disk grows.
          cp --no-preserve=mode ${root} root
          truncate -s +256M root
          e2fsck -fy root || [ $? = 1 ]
          resize2fs root

          # In sectors of 512 bytes; the first and the last MiB are for the partition table.
          esp=$((${toString cfg.espMiB} * 2048))
          root=$(($(stat -c %s root) / 512))
          truncate -s $(((2048 + esp + root + 2048) * 512)) disk
          sfdisk disk <<TABLE
          label: gpt
          start=2048, size=$esp, type=uefi, name=${esp}
          start=$((2048 + esp)), size=$root, type=${rootTypes.${arch}}, name=${cfg.label}
          TABLE
          dd if=esp of=disk bs=1M seek=1 conv=notrunc,sparse
          dd if=root of=disk bs=1M seek=$((1 + ${toString cfg.espMiB})) conv=notrunc,sparse

          mkdir $out
          ${if cfg.format == "raw" then "cp --sparse=always disk $out/disk.img" else "qemu-img convert -f raw -O qcow2 -c disk $out/disk.qcow2"}
          echo '${builtins.toJSON { system = "nixos"; arch = pkgs.stdenv.hostPlatform.parsed.cpu.name; }}' > $out/image.json
        '';
  };
}
