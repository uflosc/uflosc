# SPDX-License-Identifier: AGPL-3.0-or-later
# A stick that writes the disk of a hypervisor to a disk of the machine it is plugged into – the same disk that is tested
# as a virtual machine. It does nothing by itself: `uflosc-install` asks first, on the screen or over SSH.
{ lib, pkgs, server, ... }:

let
  install = pkgs.writeShellApplication {
    name = "uflosc-install";
    runtimeInputs = with pkgs; [ coreutils gnugrep jq parted qemu-utils util-linux ];
    text = ''
      image=${server.system.build.uflosc-image}/disk.qcow2
      # The disk this stick runs from.
      own=$(lsblk -nrspo NAME,TYPE "$(findmnt -nvo SOURCE /)" | grep ' disk$' | cut -d' ' -f1)

      if [ $# != 1 ]; then
        echo "uflosc-install DISK    writes ${server.networking.hostName} to that disk, and erases all that is on it"
        echo
        lsblk -dpo NAME,SIZE,MODEL,SERIAL,TRAN | grep -vE "^($own|/dev/(loop|zram|ram|sr))"
        exit 1
      fi

      disk=$(readlink -f "$1")
      if [ "$(lsblk -dnro TYPE "$disk" 2> /dev/null)" != disk ]; then echo "$1 is not a whole disk." >&2; exit 1; fi
      if [ "$disk" = "$own" ]; then echo "$1 is the stick itself." >&2; exit 1; fi
      if lsblk -nro MOUNTPOINTS "$disk" | grep -q .; then echo "$1 is in use." >&2; exit 1; fi
      # The image itself, and room to run a machine.
      needs=$(($(qemu-img info --output=json "$image" | jq '."virtual-size"') + 4 * 1024 ** 3))
      if [ "$(blockdev --getsize64 "$disk")" -lt "$needs" ]; then echo "$1 is too small: $((needs / 1024 ** 3 + 1)) GiB are needed." >&2; exit 1; fi

      echo "This is on $disk now:"
      lsblk -po NAME,SIZE,FSTYPE,LABEL,PARTLABEL,MODEL,SERIAL "$disk"
      echo
      echo "ALL OF IT WILL BE ERASED, for good. To go on, type: erase $disk"
      read -r answer || true
      if [ "''${answer:-}" != "erase $disk" ]; then echo "Nothing was changed."; exit 1; fi

      # Signatures of file systems, RAID and LVM, which would be found again later.
      lsblk -nrpo NAME "$disk" | tac | while read -r part; do wipefs -qa "$part"; done
      echo "Writing …"
      qemu-img convert -p -n -t none -f qcow2 -O raw "$image" "$disk"
      sync "$disk"
      # Reads it back from the disk itself; what is beyond the image does not matter.
      size=$(qemu-img info --output=json "$image" | jq '."virtual-size"')
      written="json:{\"driver\":\"raw\",\"size\":$size,\"file\":{\"driver\":\"host_device\",\"filename\":\"$disk\"}}"
      if ! qemu-img compare -q -T none "$image" "$written"; then
        echo "The disk does not hold what was written to it. Is it broken?" >&2
        exit 1
      fi
      partprobe "$disk" || true
      echo "Done. Remove the stick and restart the machine: systemctl reboot"
    '';
  };
in
{
  imports = [ ./metal.nix ];

  networking.hostName = "${server.networking.hostName}-installer";
  # Not the names of the disk it writes.
  uflosc.image = { label = "installer"; format = "raw"; };
  boot.loader.timeout = 3;

  # Who may into the hypervisor may into its installer, and whoever stands before the machine may anyway.
  users.users.root.openssh.authorizedKeys = { inherit (server.users.users.root.openssh.authorizedKeys) keys keyFiles; };
  services.getty.autologinUser = "root";
  users.motd = "The installer of uflosc. Type uflosc-install to see the disks of this machine.";
  environment.systemPackages = [ install ];
}
