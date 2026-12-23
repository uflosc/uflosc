---
title: The hypervisor
nav_order: 6
---

# The hypervisor

uflosc can be the system of a machine: NixOS with KVM, the agent on the host, which runs the virtual machines itself with
QEMU, and, unless switched off, the management layer. That one machine then is a whole cloud.

**State:** begun. It is built and tested as a disk for a virtual machine, on x86-64 with KVM inside KVM (2026-12-23). **OPEN:** an installer and a bare machine, arm64,
updates and the way back, the networks of the plan, moving, backups.

## Building it

With [Nix](https://nixos.org) on Linux. Building needs no KVM. There is no password; name your SSH key in a flake of your own:

```nix
{
  inputs.uflosc.url = "github:uflosc/uflosc";
  outputs = { uflosc, ... }: {
    packages.x86_64-linux.default = uflosc.lib.server "x86_64-linux" [
      { users.users.root.openssh.authorizedKeys.keys = [ "ssh-ed25519 …" ]; }
    ];
  };
}
```

`nix build` makes `result/disk.qcow2`, a disk for UEFI. A machine with NixOS becomes a hypervisor with the module
`uflosc.nixosModules.hypervisor` and `uflosc.hypervisor.enable = true`; its options are described in `nix/hypervisor.nix`.

At its first start the machine founds a cloud and joins it as a host. The designer answers on the machine itself only:

```sh
ssh -L 18110:127.0.0.1:18110 root@<the machine>     # then open http://127.0.0.1:18110
```

Without a login, **whoever has an account on this machine is the admin of the cloud**. The login with kernoid is described
in [The server](server.md); the module has no option for it yet (**OPEN**).

## Machines

Place a machine on the host, choose an image as its **recipe** and press **Start**. The machine becomes a whole copy of the
image, so the image can be replaced or removed later. The SSH keys of the plan are let in as `root` from the first start on; keys
changed later need [the agent in the machine](agent.md).

- **A machine goes on** when uflosc or its agent is replaced: each one is a process of its own.
- **A restart of the host** shuts the machines down properly and starts those again that were last asked to run. One that takes
  more than two minutes to shut down is cut off.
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
