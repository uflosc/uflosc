---
title: The hypervisor
nav_order: 6
---

# The hypervisor

uflosc can be the system of a machine: NixOS with KVM, the agent on the host, which runs the virtual machines itself with
QEMU, and, unless switched off, the management layer. That one machine then is a whole cloud.

**State:** begun. Built and tested in virtual machines, on x86-64 with KVM inside KVM (2026-12-23): the system, the installer,
updates and the way back. One bare machine runs it and was updated, a mini PC with an AMD Ryzen 9 6900HX. **OPEN:** other
machines, arm64, the networks of the plan, moving, backups.

## Building it

With [Nix](https://nixos.org) on Linux. Building needs no KVM. There is no password; name your SSH key in a flake of your own:

```nix
{
  inputs.uflosc.url = "github:uflosc/uflosc";
  outputs = { uflosc, ... }: {
    nixosConfigurations.cloud = uflosc.lib.server "x86_64-linux" [
      {
        networking.hostName = "cloud";
        users.users.root.openssh.authorizedKeys.keys = [ "ssh-ed25519 …" ];
      }
    ];
  };
}
```

| `nix build .#nixosConfigurations.cloud.config.system.build.…` | makes |
|---|---|
| `uflosc-installer` | `result/disk.img`, a stick that installs it on a bare machine |
| `uflosc-image` | `result/disk.qcow2`, its disk for a virtual machine with UEFI |

A machine that has NixOS already becomes a hypervisor with the module `uflosc.nixosModules.hypervisor` and
`uflosc.hypervisor.enable = true`; its options are described in `nix/hypervisor.nix`. What is said below about installing and
updating does not apply to it.

## Installing it

The machine needs UEFI, virtualization turned on in its firmware, Secure Boot turned **off**, and a cable to a network with
DHCP. Write `disk.img` to a stick of at least 16 GB, for example with `dd`, and start the machine from it.

The stick does nothing by itself. On the screen, or over SSH with your key (the screen shows the address):

```sh
uflosc-install                  # shows the disks
uflosc-install /dev/nvme0n1     # shows what is on this one, and asks
```

**All that is on the disk is erased.** `uflosc-install` goes on only when you type what it asks for, and refuses the stick itself, a
disk in use and one that is too small. It reads back what it wrote. Then remove the stick and restart.

At its first start the machine founds a cloud and joins it as a host. The designer answers on the machine itself only:

```sh
ssh -L 18110:127.0.0.1:18110 root@<the machine>     # then open http://127.0.0.1:18110
```

Without a login, **whoever has an account on this machine is the admin of the cloud**. The login with kernoid is described
in [The server](server.md); the module has no option for it yet (**OPEN**).

## Updating it

```sh
uflosc-update github:you/your-flake#cloud     # builds the system on the machine and changes to it
uflosc-update back                            # the system before this one
uflosc-update                                 # the systems that are there
```

Built elsewhere, a system is copied first: `nix copy --to ssh://root@<the machine> <path>`, then `uflosc-update <path>` there. The path is
that of `config.system.build.toplevel`. Nothing updates by itself.

- **The machines go on** while the system is replaced.
- **It is tried first.** The machine keeps the new system only if the agent on the host reports to the management layer within a
  minute and no virtual machine stopped. Otherwise it goes back by itself. That goes on when your connection is lost.
- **A new kernel** is used from the next restart on. `uflosc-update` says so.
- **At a start with a new system** the same is asked again. If the answer is no, or none comes within ten minutes, the machine
  restarts; after three tries it starts a system from before.
- **Not noticed:** a new system that works but does not let you in, because of a wrong key or network. `uflosc-update back` on
  the screen needs a login, so choose the system before in the menu of the boot loader.
- **The way back is for the system, not for the data.** A cloud changed by a newer uflosc may not be readable by an older one
  (**OPEN**: what versions promise each other).
- Systems from before stay on the disk, the last five in the menu. `nix-collect-garbage --delete-older-than 30d` removes old ones.

## Machines

Place a machine on the host, choose an image as its **recipe** and press **Start**. The machine becomes a whole copy of the
image, so the image can be replaced or removed later. The SSH keys of the plan are let in as `root` from the first start on; keys
changed later need [the agent in the machine](agent.md).

- **A machine goes on** when uflosc or its agent is replaced: each one is a process of its own.
- **A restart of the host** shuts the machines down properly, also those that are still starting, and starts those
  again that were last asked to run. One that takes more than two minutes to shut down is cut off.
- **Its console** is in the host's journal: `journalctl -u 'uflosc-vm@*'`.
- Otherwise what [The agent on a host](host.md) says holds here too: every press counts once, a disk only grows, nothing is ever
  deleted. The machines and their data are in `/var/lib/uflosc-machines`.

An image is a folder with `disk.qcow2` and `image.json` (`{ "system": "nixos", "arch": "x86_64" }`), named in the option
`uflosc.hypervisor.images`. `uflosc.lib.guest` builds one from modules of NixOS.

## Network

The machines are in a network of the host, `10.200.0.0/24` unless changed, get their addresses from it and reach the
outside through it. From outside nobody reaches them. **They reach each other**, whatever the plan says: its networks are not
built yet.

## Who may do what

| Runs as | What | May |
|---|---|---|
| `uflosc` | the management layer | read and write its own folder |
| `uflosc-host` | the agent on the host | make machines; start and stop their units, and no others |
| `uflosc-vm` | QEMU | use KVM and its network card; it sees the folder of its own machine only |

All machines run as the same user. That is one reason why the hypervisor is not for customers who do not trust each other yet
([Concept](concept.md)).
