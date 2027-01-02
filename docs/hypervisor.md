---
title: The hypervisor
nav_order: 6
---

# The hypervisor

uflosc can be the system of a machine: NixOS with KVM, the agent on the host, which runs the virtual machines itself with
QEMU, and, unless switched off, the management layer. That one machine then is a whole cloud.

**State:** begun. Built and tested in virtual machines, on x86-64 with KVM inside KVM (2026-12-23): the system, the installer,
updates and the way back, and the networks of the plan. On arm64 and RISC-V the system
starts, founds a cloud and runs a machine one reaches with SSH, so far in emulated computers only (2026-12-24); on RISC-V SSH
stood still once for minutes, the cause is **OPEN**. One bare machine runs it and was updated, a mini PC with an AMD Ryzen 9 6900HX. **OPEN:** other
machines, arm64 and RISC-V on real hardware, moving, backups. A gateway on a rented machine is linked to that mini PC; networks across hosts are tested in virtual machines only.

## Building it

With [Nix](https://nixos.org) on Linux. Building needs no KVM. There is no password; name your SSH key in a flake of your own:

```nix
{
  # Not "github:uflosc/uflosc": Nix cannot read a repository with SHA-256 yet (tried with 2.36.0).
  inputs.uflosc.url = "https://github.com/uflosc/uflosc/archive/refs/tags/v0.3.0.tar.gz";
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

For another architecture name it instead of `x86_64-linux`: `aarch64-linux` or `riscv64-linux`. Nix then needs a builder of that
architecture, or the module `{ nixpkgs.buildPlatform = "x86_64-linux"; }`, which builds everything on x86-64. For RISC-V there
is no cache of finished packages, so the first build takes hours.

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

Without a login, **whoever has an account on this machine is the admin of the cloud**.

## With a login

[kernoid](https://github.com/kernoid), or another OpenID provider, says who may in. Make the project, its roles and the
application there as in [The server](server.md#with-kernoid), with the redirect address
`http://127.0.0.1:18110/auth/callback`. Put the application's secret into a file on the machine that root alone can read,
then name both and [update](#updating-it):

```nix
uflosc.hypervisor.login = {
  issuer = "https://id.example.org";
  clientId = "…";
  clientSecretFile = "/var/lib/secrets/uflosc";
};
```

The designer still answers on the machine itself only, so the way there stays the one through SSH. Behind a proxy with TLS on
this machine, say its address: `url = "https://cloud.example.org"`, with the redirect address to match. `allowPrivate = true` is
for a provider in a network of your own, at a private address or without TLS. From anywhere else, [your own devices](#your-own-devices) reach
it through a gateway.

- `afterLogout` is where people get [after a logout](server.md#with-kernoid), such as `"http://127.0.0.1:18110/"`, once it is registered with the application.
- `cliClientId` is the application for [`uflosc login`](server.md#at-a-command-line), if people work at a command line.
- Without the secret the management layer does not start. Virtual machines run on without it.
- Whoever is root on the machine can still do everything there, also remove the login.
- The host joins its own cloud with an invite the management layer leaves for it in `/var/lib/uflosc/invite`. If its agent
  has lost its key, put the agent out in the designer and `systemctl restart uflosc`.
- To get in while the provider is down, remove the option and update, or go back with `uflosc-update back`.

## Updating it

```sh
uflosc-update github:you/your-flake#cloud     # builds the system on the machine and changes to it
uflosc-update back                            # the system before this one
uflosc-update                                 # the systems that are there
```

Built elsewhere, a system is copied first: `nix copy --to ssh://root@<the machine> <path>`, then `uflosc-update <path>` there. The path is
that of `config.system.build.toplevel`. Nothing updates by itself.

- **The machines go on** while the system is replaced.
- **It is tried first.** The machine keeps the new system only if the management layer answers the agent on the host within a
  minute and no virtual machine stopped. Otherwise it goes back by itself. That goes on when your connection is lost.
- **From 0.3.0 or older with a [login](#with-a-login)**, take the option out first, update, put it in again and update once more: the
  system that runs does the asking, and those did not get past the login. In between, whoever has an account on the machine is the admin.
- **A new kernel** is used from the next restart on. `uflosc-update` says so.
- **At a start with a new system** the same is asked again. If the answer is no, or none comes within ten minutes, the machine
  restarts; after three tries it starts a system from before.
- **Not noticed:** a new system that works but does not let you in, because of a wrong key or network. `uflosc-update back` on
  the screen needs a login, so choose the system before in the menu of the boot loader.
- **The way back is for the system, not for the data.** A cloud changed by a newer uflosc may not be readable by an older one
  (**OPEN**: what versions promise each other).
- Systems from before stay on the disk, the last five in the menu. `nix-collect-garbage --delete-older-than 30d` removes old ones.

## Machines

Place a machine on the host, choose an image under *Made from*, save and press **Start**. The machine becomes a whole copy of the
image, so the image can be replaced or removed later. The SSH keys of the plan are let in as `root` from the first start on; keys
changed later need [the agent in the machine](agent.md).

- **A machine goes on** when uflosc or its agent is replaced: each one is a process of its own.
- **A restart of the host** shuts the machines down properly, also those that are still starting, and starts those
  again that were last asked to run. One that takes more than two minutes to shut down is cut off.
- **What it writes while it starts** is in the host's journal: `journalctl -u 'uflosc-vm@*'`, until somebody opens [its console](#the-console-of-a-machine).
- Otherwise what [The agent on a host](host.md) says holds here too: every press counts once, a disk only grows, nothing is ever
  deleted. The machines and their data are in `/var/lib/uflosc-machines`.

An image is a folder with `disk.qcow2` and `image.json` (`{ "system": "nixos", "arch": "x86_64" }`; `arch` is `x86_64`, `aarch64` or `riscv64`), named in the option
`uflosc.hypervisor.images`. Its name has at least three parts, such as `you.nixos.web`; with another one the hypervisor is not built.

`uflosc.lib.guest` builds one from modules of NixOS. Its `nixos` is the system in it, with which a machine made from it is updated – a new
image is for new machines only:

```nix
  outputs = { self, uflosc, ... }: {
    packages.x86_64-linux.web = uflosc.lib.guest "x86_64-linux" [ ./web.nix ];       # uflosc.hypervisor.images."you.nixos.web"
    nixosConfigurations.web = self.packages.x86_64-linux.web.nixos;
  };
```

```sh
NIX_SSHOPTS="-J root@<hypervisor>" nixos-rebuild switch --flake .#web --target-host root@<machine>
```

## The console of a machine

The serial line of a machine, as if you sat in front of it: for when its network is broken or SSH does not answer. Nothing in the machine's network is
needed, and the host opens no port for it: its agent asks the management layer whether somebody wants a console, and carries it. What is typed and
written is encrypted between the two, also where the agent has no TLS.

- **Open it** in the designer: with the sign at the machine, *Console* in its properties, or `console web` in the terminal. It gets a tab at the bottom. All keys are for the
  machine then, but Alt+Shift+4, which closes the bar. What the machine writes is text and colours there: it sets no title, opens no link, does not touch the clipboard, and gets
  no answer to what it asks the terminal. Nothing of it is kept in the browser.
- **With an image of uflosc it is root in the machine, without a password.** Whoever opens it can do everything there: read and change all its data, and its SSH
  keys. That is why **only administrators may**, every one of them and nobody else; operators and viewers may not. Without a login only this computer gets in, as
  everywhere.
- **An administrator can switch consoles off**, for the whole cloud (on the page *Access*, or `PUT /api/v1/consoles`) or for one machine (*Who gets in* in its properties, or
  `PUT /api/v1/vms/{id}/console`), with `{"on": false}`.
  The server refuses them from then on, and closes those that are open.
- **SSH stays as it is:** only the keys of the plan, no password. Only the serial line (`ttyS0`, on ARM `ttyAMA0`) is logged in, no other terminal.
- **It comes with the image**, that is with `uflosc.lib.guest`, so wherever such an image runs: whoever reaches its serial line is root, also with another program or
  at another provider. If a machine is to ask there, turn it off in your own module:

  ```nix
  systemd.services."serial-getty@ttyS0".enable = false;       # no login there at all: you see what the machine writes, and can type nothing
  ```

- **Machines that are there already keep their system.** Their console asks for a name and a password, and the images from before have none: you see what such a
  machine writes, and cannot log in. Over SSH, [`nixos-rebuild`](#machines) with the new uflosc brings it, or a password of your own (`users.users.root.hashedPassword`, as
  its hash from `mkpasswd`); SSH goes on taking keys only. The same goes for images of others: there it is whatever they do on a serial line.
- **Log out before you close it** if something runs there. A serial line does not tell the machine that nobody is there any more: whoever opens it next finds the
  shell as you left it. After a logout there is a new one. The designer reminds you, if you typed something.
- **One at a time** has the console of a machine, one person four, the cloud sixteen. It closes after 15 minutes in which nobody types, after eight hours, when the machine goes
  off, and when the login ends.
- **If you take the role of an administrator away, end their sessions in kernoid as well:** then their console closes within seconds, if kernoid knows
  [where to tell uflosc](server.md#with-kernoid). By itself it does not: kernoid says what a person may do when they log in and not again, so they go on, and can
  open others, until eight hours after their login at most. Switching consoles off closes all at once. At a service account uflosc asks kernoid every five seconds.
- **The history says** who opened which, and when it was closed. What is typed there and what the machine answers is written down nowhere. So from the
  first time somebody opens it the host's journal gets nothing more of what this machine writes, also after the console is closed, until the machine is off and on again.
- **Where there is none**, the API says why: for machines [omaflake](host.md) runs, for those uflosc did not make, with an agent from before – and for a machine that runs since
  before the update of its host, until its next start.
- The size of your window does not reach the machine, which counts on 80 columns: `stty rows 50 cols 160` there says it. *Fit to …* above the console types that for you; Enter
  sends it off.

## Networks

Every network of the plan is a network of its own on the host:

- **In one network** machines reach each other, by name too: `db`, or in full `db.inside.internal` for the machine `db` in the
  network `inside`. Each has the address the plan shows.
- **From one network into another only [a rule](api.md#rules) leads** ([in the designer](#rules-in-the-designer)). It counts without a restart, and so does
  taking it back: what goes on over TCP ends. Between machines on different hosts both ask. Whoever may reach a machine finds it by its full name, such
  as `db.back.internal`. After a restart of the host the last rules count before a machine starts, also without the management layer.
  A machine in two networks is in both; between networks, its first one counts. It does not pass anything on unless you set it up to.
- **A network can be closed**: choose *Only what rules allow* at it, under *Between its machines*. Then its machines reach each other only where a rule allows it. That
  counts at once too, and what is allowed goes on without a pause. The host stands between them: all they send each other passes it, which takes it some work, and
  what is meant for all, such as looking for printers and names with mDNS, does not arrive.
- **What machines reach outside the cloud** their network says ([below](#what-is-outside)); a new one leads to the internet only. From outside
  nobody reaches a machine; the host reaches every one.
- **Without a network** a machine gets an address of `10.200.0.0/24` (`uflosc.hypervisor.address`). It reaches everything outside, also
  the network its host is in, and no other machine.
- **No machine passes for another.** In a network it sends with the card's and the IPv4 address of the plan only; anything else, also
  IPv6, the host drops. So a machine that passes on for others with *their* addresses, such as a router or a VPN server without
  NAT, does not work. Without a network only the address of the card is checked.
- **A change counts from the next start** of a machine from the designer. A restart of the host, or from inside the machine, does
  not bring it.
- **Addresses the host uses itself** cannot be a network's: the machine then does not start, and the designer says why.
- **If a machine does not start**, the designer shows what QEMU said last, and never what the machine itself wrote on its console. All of it is in the journal of the host: `journalctl -u 'uflosc-vm@*'`.

### What is outside

*What they reach outside*, at a network, has three answers:

| Answer | Internet | The network the host is in, such as the one at home | The host itself |
|---|---|---|---|
| **The internet only** – new networks | yes | no | no |
| **Everything** – networks from before this could be chosen | yes | yes | yes |
| **Nothing** | no | no | no |

- **The internet** is every address of IPv4 that is not private or kept for something else. What has a public address counts as the
  internet, also when it is next to the host, and so does the host's own.
- **It counts at once**, without a restart of the machines. What goes on with somebody who is out of reach then, ends.
- **What a machine always has**: the addresses and names of its network, answers to its host, and the management layer on
  its host for [the agent in it](agent.md), at port 18111. An agent that reaches the management layer on *another* host at a private address
  needs *Everything*.
- **Names**: with *Nothing*, names of the outside are not looked up, because a question gets out too. With *The internet only* the
  host asks its own name server for the machines, so they may learn names from the network it is in. Names that end in `.internal`
  are the cloud's: they are never asked for outside, so a machine does not find others of that kind either.
- **In several networks** the first of a machine counts, as the way out. It does not get out through another one, whatever is set up in
  the machine. Only names it can still ask for there, if that one leads outside: to keep a machine from that too, put it only into
  networks that let nothing out.
- **Rules between networks** and web addresses have nothing to do with it.
- **After a restart of the host** it is the same before a machine starts, also without the management layer.
- **Not for machines in omaflake**: they leave through the computer they run on, and uflosc does not see that.

An older agent on a hypervisor cannot enforce this. The host then says that the rules are not in force, until it is updated.

### Rules in the designer

- **Draw one** from the round handle at the right of a machine or network to whoever is to be reached, or press **+ Rule**. Then choose
  with what, such as SSH, PostgreSQL or ports of your own. Rules are the dashed arrows, led around the boxes.
- **Who gets in** at a machine lists open networks, rules and web addresses. Below, ask whether another machine reaches it, with what,
  and why or why not. That is what the plan says.
- **The way out** of a machine in several networks is marked at them: that network says what it reaches outside. Another one is made it there.
- **Before a network is closed**, it shows which machines then lose each other; before less is let out of it, which lose that.
- **What it reaches outside** at a machine says what its network lets out, and which network that is.
- **Whether a host has taken the rules up** stands at the host, under *Agent*; while one has not, also at the rule.

The firewall in the machine itself still has its own say.

A machine can be in ten networks. For the short names the image must take the domain of the network from DHCP, as those of
`uflosc.lib.guest` do since 2026-12-23; in others, and in machines made before, only the full names work. On different hosts machines reach
each other if the hosts are linked (below). From
outside a machine is reached at a web address or a port only (below). **OPEN:** an exception for machines that are routers, IPv6.

## Several hosts, and a gateway

Hosts are linked with WireGuard. A network then spans all linked hosts it has machines on, with the same names and addresses, and
still no way leads from one network into another. Nothing has to be set up in the machines.

- **A host everybody reaches** has an address in the plan, *Reached from everywhere at*: `203.0.113.7:51820`. UDP port 51820 has to be
  open there. A host without one, behind a router at home, goes to the others by itself.
- **Two hosts that both let nobody in** need a third one between them. That can be a **gateway**: a small rented machine that
  runs no virtual machines, needs no KVM and only connects. `uflosc.lib.gateway "aarch64-linux" [ … ]` is its system, built like the one
  above; on a NixOS of your own it is `uflosc.gateway.enable = true`.
- **The gateway could read what it passes on**: it is encrypted from host to gateway and from gateway to host. Use one of your own.
- **The link lives on** without the management layer, and comes back when a host restarts.
- **After a restart of a gateway** the hosts notice within half a minute: every ten seconds the agent sends each host it knows the way
  to one empty packet, and WireGuard makes a new session when nothing comes back. Where the agent does not run, it can take three minutes.

A gateway, and every host that cannot reach the management layer directly, joins through its link:

1. On the machine, `uflosc-host key` shows its public key.
2. In the designer, add the host with that key (*Key of its link*) and, for a gateway, its address. Then press **Invite its agent**.
3. On the machine, `uflosc-join` takes the invite. It waits up to a minute for the link.

The private key is made on the host and never leaves it; only root reads it there. Between the hosts, `10.201.0.0/16` is used, which
no network of the plan can have.

A machine on a host with omaflake links itself: [The agent in a machine](agent.md#into-its-networks).

**OPEN:** an address that is a
name and changes later (it is looked up when the link is made); the agent in a machine on a host without the management layer.

## Web addresses

A machine in a network can have web addresses, such as `www.example.org`: in the designer, **Add a web address** on the machine, with the
port it listens at for HTTP. Everybody on the internet then reaches it there with HTTPS.

- **A host everybody reaches takes the requests**: a gateway, or a hypervisor with an address of its own. TCP ports 80 and 443 have to be
  open there. It passes them on through the link; the machine itself needs no public address and no certificate.
- **The entry in DNS**: an `A` record of the name with the address of that host, and an `AAAA` if it has one of IPv6. Make it where the domain is managed, or let uflosc
  answer for a zone ([below](#dns)). The management layer [looks whether it leads there](#what-others-see).
- **The certificate comes by itself**, and is renewed: Caddy asks Let's Encrypt for it as soon as the address is in the plan. That accepts
  the terms of Let's Encrypt, and every name with a certificate is listed publicly. Another service with ACME, or `internal` for
  certificates nobody trusts, is set with `uflosc.ways.authority`.
- **Nothing else opens.** The firewall on the machine's host lets that one gateway reach that one port. The machine's own firewall has to
  let the port in too.
- **The gateway reads these requests**: HTTPS ends there. From there to the machine's host they are encrypted by the link.
- The machine learns who asks from the header `X-Forwarded-For`.

The designer shows at the machine why there is no certificate; more is in `journalctl -u uflosc-ways` on that host. Which certificate there is, who
made it and until when it is good, is in the API at `ways` of the cloud: the host asks its own web server for it, as everybody would.
**OPEN:** HTTPS up to the machine.

## Redirects

One or several names can lead to a web address elsewhere, such as `example.org` and `www.example.org` to `https://www.example.com`, without a machine
for it: in the designer, **+ Redirect** on the page *Domains*.

- **A host everybody reaches answers**, as for [web addresses](#web-addresses): with HTTPS and a certificate of its own for every name. What comes
  to port 80 is led to HTTPS first.
- **In a zone of this cloud the names get their entries by themselves**, also the zone itself. Elsewhere, enter what the designer shows.
- **The path goes along** unless you switch that off: `https://example.org/help?a=b` leads to `https://www.example.com/help?a=b`. A path of the target
  comes before it. Switched off, everything leads to exactly the target, which may then have a query of its own.
- **Temporary by default** (302). Browsers remember a permanent one (301) for long, also after it was changed or taken out here: choose it once you
  are sure that it stays.
- **The target** begins with `https://` or `http://` and has no name or password in it. Write names with letters beyond ASCII as `xn--…`, other such
  signs with `%`. Nobody gets to another server than that one, whatever they ask for.
- **No circles:** a redirect that leads back to itself, also by way of others of this cloud, is refused. What a server elsewhere answers is not looked at.
- A name is either a web address or redirected, and has no records `A`, `AAAA` or `CNAME` of your own. Others, such as `MX`, stay possible.
- A host whose agent is older than this does not answer for these names, and does not say so: update it first.

## Ports from outside

What is not a web page gets a port: Git over SSH, say. In the designer, **Add a port** on the machine, with the port of the host and the one the
machine listens at. With `2222 → 22`, everybody on the internet reaches the machine's SSH at port 2222 of that host:

```sh
git clone ssh://git@git.example.org:2222/me/project.git
```

- **A host everybody reaches takes the connections**, over IPv4 and, if it has it, IPv6: the same as for web addresses. A firewall in front of it,
  such as the one of whoever rents it out, has to let the port in; its own opens by itself.
- **The name is up to you.** A web address of the machine at the same host leads there already. Otherwise write an `A` record.
- **TCP only**, and what is said is passed on unread. If it is to be secret, the machine has to encrypt it, as SSH does.
- **The host keeps its own ports.** 53, 80, 443, 18110 and 18111 are refused in the plan. Those that its NixOS configuration opens, port 22 with
  its SSH too, and whatever something else listens at stay with the host, and the designer says so at the machine. To give port 22 to a machine,
  move the host's SSH first, `services.openssh.ports = [ 2200 ];`, and **try to log in there** before you close the old connection.
- **The machine does not see who comes**: every connection has the address of the host that passed it on. So do not lock out addresses there
  after wrong passwords, or everybody is out; allow keys only. OpenSSH does so by itself from 9.8 on. The images of `uflosc.lib.guest` have that
  switched off while they take keys only; in a system of your own set `services.openssh.settings.PerSourcePenalties = "no";`, elsewhere
  `PerSourcePenalties no` in `sshd_config`. Machines that are there already keep their system until you update it.
- **Unless it is told**: tick *Tell the machine who connects* (`proxy = true` in the text), and the host says so first, with the
  [PROXY protocol](https://www.haproxy.org/download/3.4/doc/proxy-protocol.txt), version 1. A mail server needs that. The program in the
  machine has to expect it and to believe nobody else: for kernoid `mail.trusted_proxies` with the address of that host between the hosts,
  `10.201.…`. SSH does not understand it. A host older than 0.3.0 passes on without saying anything; update it first.
- **Switch it on first, and at every port** of that host that leads to a program which believes it; only then name the host there. At a
  port without the switch, whoever connects can send such a header themselves, and the program takes them for whomever they say. Taking it
  back goes the other way round: the program first, then the switch. In between, the answers do not fit what was asked, and other mail
  servers may give up; stop the program for that moment, and they try again later.
- **Taken back, it ends**: what goes on over a port ends with it. A change at one port leaves the others alone.
- One port has at most 1024 connections at a time. The next ones wait.
- The firewall on the machine's host lets that one host reach that one port. The machine's own firewall has to let the port in too.
- A host whose agent is older than this does not listen, and does not say so: update it first.

More is in `journalctl -u uflosc-ports` on that host. **OPEN:** UDP; a limit for each address.

## Leaving through another host

A machine leaves for the internet through the host it is on, and others see the address of that one. At home it changes, and many servers take no
mail from there. With `leaves_through` the machine leaves through another host, such as your gateway, and has its address:

```toml
[vm.mail]
host = "metal"
leaves_through = "gate"
```

- **A host everybody reaches** lets it out, and the machine is on a hypervisor of yours. All machines of one host that do this leave through the same
  one. In the designer it is *Way to the internet* at the machine, in the API `leaves_through`, the id of the host; a change that does not mention it leaves it as it is.
- **Everything to the internet takes that way**, not the mail alone, and the answers come back on it. What is not on the internet stays as it
  was: the other machines, and the network around its own host if its network lets it there. The network around the other host it does not reach.
- **It never leaves from home instead.** While the other host or the link is away, nothing gets out; a mail server keeps what it has and tries
  again.
- **Only what its network lets out** gets out, here as well ([networks](#networks)).
- **The other host could read it**, as with everything it passes on, unless it is encrypted; and what the machine does wrong is put down to the
  address of that host.
- IPv4 only, like all of a machine's ways out.
- Both hosts need the agent of this version. One from before at the machine's own host lets it out there as before; the cloud says so in the API (`leaving`).

## Your own devices

A laptop or a phone can link itself to the cloud, with the ordinary WireGuard, and then opens the designer under a name such as
`https://cloud.example.org`. Nobody else gets to it: from outside that name has no address.

It needs [a login](#with-a-login), a host everybody reaches with the agent of this version, such as your [gateway](#several-hosts-and-a-gateway), and a
zone of [your own DNS](#dns) for the name. An administrator says once where devices get in:

```sh
uflosc vpn cloud.example.org --host gate
```

`uflosc vpn` alone says how it is and what is missing, `uflosc vpn --off` ends it once no device is left. In the options of the
hypervisor the login then has this address, `login.url = "https://cloud.example.org"`, and the application in kernoid
**two redirect addresses**: `https://cloud.example.org/auth/callback` and `http://127.0.0.1:18110/auth/callback`. With the second one the way
through SSH stays open, also when the gateway is down.

Then each device:

```sh
uflosc enroll MacBook --system mac --file MacBook.conf      # also linux and windows
uflosc enroll iPhone --system phone                         # a code to scan with the WireGuard app
```

- **The private key is made where you run this** and is in that file or that code only. The cloud gets the public one. Nobody can
  show the configuration again: for a device that lost it, enroll a new one.
- **A device gets to the designer and nowhere else:** to no machine, no port of a host, no other device, and not to the internet through the
  cloud. A [rule](#networks) from `device.MacBook` lets it to a network or a machine; only administrators make those. Its
  configuration then needs the new addresses in `AllowedIPs`, as `GET /devices/<id>/setup` has them in [the API](api.md). Nothing in the cloud can begin to talk to a device.
- **Being linked is no login.** Whoever has the device still has to sign in.
- **The link ends at the gateway, TLS at the host of the designer:** a gateway you rent passes on what it cannot read.
- **The certificate comes by itself** over DNS, from Let's Encrypt or the authority in `uflosc.ways.authority`. With it the name is in the public lists
  of certificates, so it is no secret.
- **A session ended in kernoid may go on here** for up to eight hours: kernoid does not reach the designer under that name either, so it cannot tell it.

### Which names a device asks the cloud for

| System | Only the name of the designer? | How |
|---|---|---|
| Linux with systemd-resolved | yes | in the configuration |
| macOS | yes | a command to run once, which `uflosc enroll` shows. It writes `/etc/resolver/cloud.example.org` |
| Windows | yes, **OPEN:** not tried | a command to run once, which `uflosc enroll` shows |
| iOS, Android | **no**: while it is linked, all names | `DNS = 10.202.0.1`. The WireGuard app for iOS has no way to ask for one name only; for Android this is **OPEN** |

A phone's other names are then looked up by your gateway, which asks the name servers of the world itself and keeps no list. What the phone opens does not go
through the cloud.

**OPEN:** tried in virtual machines with Linux only, not on a real phone, Mac or Windows. IPv6 inside the link is not there.

### A device that is lost

```sh
uflosc revoke MacBook
```

The gateway lets go of it with the next reports of its agent, usually within twenty seconds, also in the middle of something; `uflosc vpn` names it until the
gateway has said so. If nobody hears from the gateway, the device is out once it is back. End the person's sessions in kernoid as well: the browser on the
device may still be signed in there.

## A mail server

What a mail server needs is all here. With a gateway whose address stays, `mail.example.org` as its name and `example.org` as the domain of
the addresses:

1. **The machine** leaves through the gateway (above), and the gateway passes its ports on and says who connects:

   ```toml
   [vm.mail]
   leaves_through = "gate"

   [[vm.mail.address]]        # for the certificate, see below
   name = "mail.example.org"
   port = 80
   through = "gate"

   [[vm.mail.port]]           # the same again for 465, 587 and 993
   outside = 25
   inside = 25
   through = "gate"
   proxy = true
   ```

   Believe the PROXY protocol only from the gateway's address between the hosts ([ports](#ports-from-outside)). Whoever believes it from
   everybody, or takes the gateway for a friend, makes an open relay.
2. **DNS**: in a zone your hosts answer for, the address of `mail.example.org` is there by itself. Enter `MX` at `example.org` with the server
   `mail.example.org`, and as `TXT` what the mail server tells you: SPF (`v=spf1 mx -all`), DKIM and DMARC.
3. **The name of the address** (PTR) is set by whoever gave you the address of the gateway: to `mail.example.org`. Many servers take nothing
   from an address whose name does not lead back to it.
4. **The certificate**: port 80 and 443 of the gateway belong to uflosc, and the machine needs one of its own for mail. The web address in step
   1 leads what the authority asks at `mail.example.org` to port 80 of the machine, where a program for ACME answers. On NixOS:

   ```nix
   security.acme = {
     acceptTerms = true;
     defaults.email = "postmaster@example.org";
     certs."mail.example.org" = { listenHTTP = ":80"; extraLegoRenewFlags = [ "--reuse-key" ]; };
   };
   networking.firewall.allowedTCPPorts = [ 80 ];
   ```

   `--reuse-key` keeps the key, so that a [`TLSA` record](#mail-that-is-only-delivered-to-your-server-dane) stays right. The gateway has a certificate for the name as well, for the web.
5. **Whoever rents you the gateway** may keep port 25 closed, in or out. Ask for it to be opened, and try both directions.

## DNS

A host everybody reaches can answer for zones of DNS, such as `cloud.example.org`. Every web address in a zone then leads to the
right host by itself, a new one at once.

1. In the designer, add the zone on the page *Domains* and choose the host that answers for it, which needs an address of IPv4 in *Reached from
   everywhere at*. TCP and UDP port 53 have to be open there.
2. Where the domain above is managed, enter once what the designer shows at the zone: `cloud.example.org NS ns.cloud.example.org`
   and `ns.cloud.example.org A 203.0.113.7`. Other entries at and below `cloud.example.org` there no longer count. If at least two name
   servers are asked for there, [give the host two names](#names-of-your-own-for-the-name-servers).

- **With IPv6 too**: write *Its address of IPv6* at the host. The name server and the web addresses that lead through it then get an `AAAA`
  beside the `A`, and the designer shows the one to enter above. The machines need no IPv6 for that: the host passes on over IPv4. Many ask
  IPv6 first, so everybody has to reach the host there: try it from outside, with TCP 80 and 443, and 53 with TCP and UDP.
- **It answers for its own zones and nothing else** (NSD); it looks up nothing for others. Everybody can ask for the names in it.
- Answers may be remembered for five minutes, and for one minute that a name does not exist.
- The zones live on without the management layer, for at least five weeks: then [their signatures](#signatures-dnssec) end.

### What others see

Whether DNS out there fits the plan, the management layer looks up itself, and the API says it:

- **For a zone** (`delegation`), what is entered where the domain above is managed: which name servers, with which addresses, and whether the
  entry for DNSSEC is there and right. The name servers of the domain above are asked, not a resolver, which would remember what was.
- **For a web address** (`ways`, `dns`) and every name of a redirect (`redirects`, `web`), which addresses it has, and whether those are the ones of the host that takes its requests. The resolver of the
  computer the management layer runs on is asked; what it remembers counts until it forgets it.

Every name is looked up when it is new, then every hour, and every five minutes while something is not as it should be. `POST
/api/v1/zones/<name>/check` and `POST /api/v1/ways/<name>/check` look at once, at most every ten seconds. Only names of the plan are looked up;
the servers asked learn of them and the address of the management layer. Where nobody can be asked, it says `unknown`, and nothing else changes.

### A second name server

While the only host that answers for a zone is down, nothing in the zone is found, also not where its mail goes. So choose
a second host that everybody reaches under *Servers* of the zone, at best with another provider. Up to four hosts can answer for one zone.

- **All of them say the same.** Every change goes to each of them from the management layer; they do not ask each other.
- **Each has a name in the zone**: `ns`, `ns2`, `ns3`, `ns4`, or [the ones you choose](#names-of-your-own-for-the-name-servers). It keeps that
  as long as it has the zone. No web address or record can take one of these names, chosen or not.
- **Enter the new one above too**, as the designer shows: another `NS` with its `A`, and `AAAA` if it has one.
- Every host needs a public address of its own. The new one is named in the zone once its agent says that it answers with signatures; an
  older agent has to be updated first.
- The names are found then, not more: a web address still leads to the one host that takes its requests.

**To move a zone to another host**, nothing has to be down and no record is written again:

1. Under *Servers* of the zone, choose the new host as well.
2. Where the domain above is managed, add the new name server, and take out the old one.
3. Wait until nobody remembers the old one any more: as long as the entries there may be remembered, often one or two days.
4. Take the old host out there. The new one keeps its name, such as `ns2`, and the entry for DNSSEC stays as it is.

### Names of your own for the name servers

Write them under *Servers* of the zone, at the host: one to four, each one label in the zone, such as `ns1 ns2`. In the API they are
`name_servers` of the host. The zone then names exactly these, signed like everything else, and the designer shows the entries to make above:

```
example.org      NS  ns1.example.org
example.org      NS  ns2.example.org
ns1.example.org  A   203.0.113.7
ns2.example.org  A   203.0.113.7
```

- **Some registrars only take two name servers or more.** With two names for one host you get past that. It makes nothing safer: both lead to the
  same machine, and while it is down, nothing in the zone is found. For that, [a second host](#a-second-name-server) has to answer. Some
  registrars and registries also want two different addresses; then only a second host helps.
- **The addresses are entered above as well**, often called *glue* or *host objects*: the names are in the zone itself, so nobody could find them
  otherwise.
- **To change names that are entered above already**, first write the new ones beside the old ones (`ns ns1 ns2`), change the entries above, wait as
  long as the old ones may be remembered, often a day or two, and only then take the old ones out. The entry for DNSSEC stays as it is.
- Empty, a host has its usual name again. The next host never gets a name that was chosen for another one.
- **Update the management layer first, then choose.** Hosts from 0.2.0 on answer with the new names without an update. One from before, which does
  not sign, still says `ns` is the name server of the zone, but finds the chosen names with their addresses.

**OPEN:** names outside the zone for hosts of the cloud, such as one pair of names for several zones.

### Name servers elsewhere

Others can answer for a zone beside your hosts, such as the name servers of a registrar. Under *Records* of the zone, add a record of type `NS` with the
name `@` that leads to the server, such as `ns.example.net`. The zone then names it beside its own, signed like everything else, and the
designer shows it with the entries to make above, without an address: that is the business of its own domain.

- **The other one has to know the zone**, or whoever asks it finds nothing. It gets it once it [may fetch it](#letting-others-fetch-a-zone); this
  record alone does not do that.
- **The entry for DNSSEC waits for it.** The management layer asks every such server itself, over TCP and at each of its addresses, for the
  zone and its key. The designer only shows the entry once all of them answer with good signatures of this cloud, and says what is wrong
  with one that does not. They are asked again every ten minutes, and every minute while something is wrong; nobody else is asked.
- **Is the entry made above already**, take it out there *before* you add a name server elsewhere, and make it again when the designer
  shows it. A server that answers without your signatures is not believed by anybody who checks them.
- A server that signs the zone with a key of its own does not get along with this: one zone, one key.

### Letting others fetch a zone

A name server elsewhere can fetch a whole zone from your hosts (AXFR) and is told when it changes (NOTIFY). **Nobody may, unless you name them**,
for every zone of its own. In the designer that is under *Transfers* of the zone, in the API `/api/v1/transfers`; for administrators only.

- **With a key** (TSIG): both sides know a secret, and everything they say to each other about the zone is signed with it. uflosc makes the secret
  and **shows it once**; or write in the one the other side made, in base64, 16 to 128 bytes. The key is for `hmac-sha256`, or `hmac-sha384` or
  `hmac-sha512` if the other side asks for it. MD5 and SHA-1 are not taken.
- **From which addresses** it is fetched, up to eight. With a key they are a second barrier and may be left out. Without a key they are all there is,
  and have to be named: an address says little about who is there, so take a key wherever the other side can.
- **Whom to tell** of changes, up to eight addresses, at port 53. Without one, the other side looks by itself, after an hour at most.
- **The name of the key** has to be the same at both sides. uflosc makes one up, such as `k0a1b2c3d4e5f.example.org`. Every other side has a key of its
  own for every zone: then one can be taken away without the others.
- **To change the key** without a gap: add a second one, enter it at the other side, and take out the first once the zone still arrives there.
- The zone goes out as it is, with the signatures of your cloud, so the entry for DNSSEC above it stays. The key it is signed with never does.

With a provider who takes zones from elsewhere, often called *secondary DNS* or *slave*:

1. Name them in uflosc, with the addresses their help names for fetching and for NOTIFY, and let uflosc make a key.
2. There, enter the zone, the public address of your host as its *master* or *primary*, and name, algorithm and secret of the key.
3. Wait until their name servers answer. Then add [a record `NS`](#name-servers-elsewhere) for each of them, and enter them above as well.

If they make the key, do it the other way round: write their name, algorithm and secret into uflosc.

- **The secret lies** in the journal of the cloud, encrypted with a key that comes from `cloud.key`, and on the hosts of the zone in
  `/var/lib/uflosc-secrets`, which the agent writes and only the name server reads. On its way there it is sealed to that host. The API, the history
  and [the cloud as text](description.md) never say it. Whoever has the folder of the management layer with `cloud.key` in it has the secrets too.
- **Hosts need the agent of this version.** One from before goes on answering for its zones, but nobody fetches any from it.
- **Serial numbers** are the same on all hosts and only go up, also when the clock of the management layer was set back.
- Taking somebody out ends the fetching. What they have they keep, and answer with until the signatures end: take their records `NS` out first.

**OPEN:** fetching only what changed (IXFR); which rules the providers have for names of keys; whether a provider leaves the signatures as they
are, which the designer says once there is a record `NS` for them.

### Zones managed elsewhere

The other way round, your hosts can answer for a zone that is managed somewhere else, as one of its name servers (*secondary DNS*, *slave*). They fetch
it from there (AXFR, and IXFR for what changed), ask again as often as the zone says, and at once when they are told that it is new (NOTIFY). In the designer
that is *+ Zone* on the page *Domains*, *Managed elsewhere*, in the API `/api/v1/copies`; for administrators only.

1. Name the zone, the hosts that are to answer for it, one to four with an address everybody reaches, and the addresses of the name servers it is fetched
   from, up to eight. Let uflosc make a key (TSIG), or write in name, algorithm and secret of theirs. The secret is shown **once**.
2. There, allow your hosts to fetch the zone, by that key and, if they ask for it, by the addresses of your hosts. Let them send NOTIFY to these addresses as
   well, signed with the same key.
3. Wait until every host says which serial number it has. Only then enter your hosts as name servers there.

- **uflosc changes nothing in such a zone and signs nothing.** With the signatures of the other side, others believe what your hosts say. Records, web
  addresses and redirects in it are refused, and the answer says where they have to be entered. A name below it can be a zone of your own if the other side
  hands it on to your hosts.
- **Only the name servers you named are asked and believed**, and with a key only if they show it too: a NOTIFY without the key is not heard, and the change then
  comes when the host asks by itself. Without any key the addresses are all there is, so take one wherever the other side can.
- **Your hosts hand it to nobody.** Who else may fetch it is decided where it is managed.
- **To change the key** without a gap: add a second one, enter it at the other side, and take out the first once that one is used there.
- **When the other side is away**, the hosts go on with what they have, also after a restart, for as long as the zone says (*expire* in its `SOA`). After that they
  answer with an error, as they should, until it is back. Your own zones have nothing to do with that.
- **What is wrong is said for every host**, in the words of what happened: they cannot be reached, refuse, do not know the key, or have another secret for it. It is
  also among the [events](api.md#events).
- **A zone is fetched with its serial number.** If it was made anew elsewhere with a smaller number, your hosts keep the old one: take it out here and add it
  again, and it is fetched anew.
- **The secret lies** where those for [letting others fetch a zone](#letting-others-fetch-a-zone) lie. The fetched zones are in `/var/lib/uflosc-dns`, which only
  the name server reads.
- **Hosts need the agent of this version.** One from before goes on with everything else, and is shown as too old for it.

### Names for changing addresses (DynDNS)

Most connections at home get another address every now and then. Whatever is there – a router, a NAS, a server – can say by itself where it is now, and a name in
your zone leads there. uflosc speaks the protocol all providers of this speak (`dyndns2`), so routers and programs such as `ddclient` can do it as they are. In the designer
that is *+ DynDNS name* on the page *Domains*, in the API `/api/v1/dynamics` and `/api/v1/updates`; for administrators only.

1. Say **where devices report**: a name of its own, such as `dyn.example.org`, at a host that is reached from everywhere. That host gets a certificate for it. In a zone
   of yours the name is entered by itself; otherwise enter it where that domain is managed.
2. Make **an access for each name**, such as `home.example.org`. Its user name and its password are made up; the password is shown **once**.
3. Enter it in the device:

| | |
|---|---|
| Address to report at | `https://dyn.example.org/nic/update?hostname=home.example.org&myip=…` |
| User and password | as shown, by HTTP Basic |
| In a FRITZ!Box: Internet → Permit Access → DynDNS, *User-defined* | `https://<username>:<pass>@dyn.example.org/nic/update?hostname=<domain>&myip=<ipaddr>,<ip6addr>` – with the angle brackets, which the box fills in |

OPEN: this was tried with `ddclient` and `curl`, not with a real FRITZ!Box.

- **An access changes one name and reads nothing.** Another name is answered with `nohost`. A new password makes the one before worthless at once; without the access,
  the name has no address any more.
- **With a comma in `myip`, that is all it has:** an address of a kind that is missing is taken out of the zone. Without one, only the kind it names changes. Without
  `myip` it is the address the report comes from.
- **`<ip6addr>` is the address of the router,** not of what is behind it. For a server behind it, let that server report its own.
- **Only addresses others reach are taken.** Private ones, and those a provider shares among its customers (`100.64.0.0/10`), are answered with `911`; why is shown at the
  name.
- **Others remember such an address for 60 seconds** instead of five minutes. The zone is signed as ever, and everybody who fetches it gets the change.
- **The addresses are not in the journal,** only who may report them: they are in `addresses.json` beside it. If that file is lost, the name leads nowhere until the
  device reports again.
- **Not more than one change in ten seconds,** and five at once; after that the answer is `abuse`. Reporting the same address again is always fine.
- **From outside there is nothing but this.** The host answers `GET /nic/update` at that name and nothing else, and passes it on through the link to a port of the management
  layer (18112) that knows nothing else either. While the management layer is away, nobody can report, and the names keep their addresses.
- **The host needs the agent of this version,** and if the management layer runs without the NixOS module, it needs `--updates` ([the server](server.md)).
- OPEN: dynamic updates of DNS itself (RFC 2136) are not taken.

### A host whose address changes

A host at home, or a gateway there, has no address that stays. Say so at the host (*Its address changes by itself*, `changing` in the API): the endpoint is then where it is at first, and uflosc
follows it from there. Its web addresses, the names of its zones and the links of the other hosts lead to the new address, and nothing of that is in the journal.

**Where it is** is found out in this order, and nobody on the internet is asked:

1. The host looks which address it talks to the internet with. A public one counts.
2. Behind a router, the other hosts of the cloud say from where it talks to them. What they heard before its address last changed does not count.
3. Only if you enter one, **a service elsewhere** that answers with the address a question came from, and nothing else (`address_service`). It is asked every five minutes
   at most. uflosc suggests none: whoever runs it learns your address.

- **How long it is away** after a change, measured in `nix/test-changing.nix`: 14 seconds with the address on its own card, 19 behind a router.
  A host at a name that nobody else can tell is found 34 seconds after the name says the new address.
- **IPv6 is followed if the host has an address of it in the plan.** A router lets nobody in from outside with IPv6 unless you tell it to, so uflosc enters none by itself.
- **A provider that shares addresses among its customers** (CGNAT) lets nobody in with IPv4. If the host itself has such an address (`100.64.0.0/10`), that is said at once.
  Behind a router it does not show; so the host that hears it from outside tries every minute whether web addresses and DNS answer there, and it is said if
  not. Then a [gateway](#several-hosts-and-a-gateway) elsewhere is the way.
- **If no other host is reached from everywhere,** not even the one with the management layer, the others can only find it by a name: give it an endpoint such as
  `home.example.net:51820`, a name that whoever is responsible for the address keeps right. When nothing comes from there for 30 seconds, that name is looked up again.
  With a name, a host answers for no zones.
- **A zone at such a host is a bad idea.** Where the domain above is managed, the address of the name server is entered by hand, and uflosc does not change it there: after
  the next change the whole domain is away until you do. The zone says so (`changing` in the API). Better let a host answer for it that stays where it is, or
  [name servers elsewhere](#letting-others-fetch-a-zone).
- **The other hosts are believed** when they say where such a host is, if it cannot say so itself. Somebody who has taken over one of them could lead its web addresses
  elsewhere.
- **The hosts need the agent of this version.** With one from before, everything stays where the plan says, and it is said that it is too old.
- OPEN: machines that link themselves to the cloud look up a name only once; after a change they wait for the management layer to tell them.

### Telling providers elsewhere

A name you have at a provider elsewhere can lead to such a host too: the host tells the provider each new address itself. That also helps the cloud: the other
hosts find one again by a name, with an endpoint such as `home.example.net:51820`, even while nobody reaches the management layer. It is
*Providers* at the host in the designer, `/announcements` in the API, for administrators; there are two ways:

- **Over the web** (`dyndns2`, as most providers of changing addresses speak it): the address to report at, which has to start with `https://`, a user name and a
  password.
- **By an update of DNS** (RFC 2136): the name server, the zone and a key (TSIG), yours or one uflosc makes. The name then has exactly the addresses of the host, for
  60 seconds; whatever other addresses it had is gone. An answer without the key is not believed. With BIND, allow the key that one name only:
  `update-policy { grant <key> name home.example.net. A AAAA; };`

What to know:

- **Only what changed is told,** and no more than one try in a minute; once in 25 days it is told again, because some providers forget names nobody reports.
- **After a refusal it stops** (a wrong password, a name that is not yours, `abuse`), and goes on once you changed something there. When the provider says that it has
  trouble, the next try is half an hour later. The cloud says what was taken last, and the `problem`.
- **Nobody is told by default,** and nobody but the provider you entered. It learns the address, the name, and that uflosc asks.
- **Passwords and keys are not shown again.** In the journal they are encrypted, and sealed on their way to the one host that needs them. Whoever enters another
  address or user name has to enter the password again.
- **IPv6 is told only** if the plan has an address of IPv6 for the host.
- Tested against BIND and a small server that speaks `dyndns2`. **OPEN:** how the providers out there behave; some take only one address in `myip`, not both with a
  comma between them.

### Signatures: DNSSEC

Every zone is signed. With one more entry where the domain above is managed, others can tell that an answer is yours and was not changed on
its way, and nobody can answer in the place of your name servers. Mail servers need this too, to be sure whom they talk to (DANE).

1. Wait until the designer shows the entry at the zone: it does as soon as all name servers of the zone answer with signatures.
2. Enter it where the domain above is managed: the `DS`, or the `DNSKEY` if they ask for the key instead.

- **The management layer signs**, once for all name servers. The hosts get finished zones and have no key. The key of a zone comes from
  `cloud.key`, which the management layer keeps in its folder: **who loses that one has to change the entry above**, so back it up.
- **Signatures are good for 45 days** and made anew every week. While the management layer is away, the zones stay as they are for at least
  38 days. After that, those who check signatures find nothing in a zone with that entry any more: take the entry out before, if it is to be
  away for longer.
- **To leave**: before a zone goes to name servers other than those of uflosc, take the entry out above and wait as long as it may be
  remembered, often a day or two.
- All names in a zone can be listed by everybody: signed zones say which name comes next (NSEC). Do not put secrets into names.
- The algorithm is ECDSA on P-256 with SHA-256 (13), which is known everywhere.

### Records of your own

Under *Records* of the zone in the designer, and as `/api/v1/records` in the API, administrators write what else a zone says: `A`, `AAAA`, `CNAME`,
`MX`, `TXT`, `SRV`, `CAA`, `TLSA` and `NS` for a name that another name server answers for, or for [one that answers for the whole zone as
well](#name-servers-elsewhere). So a domain that takes mail can live in a zone:

| Name | Type | Says |
|---|---|---|
| `@` | MX | `10 mail.example.org` |
| `mail` | A | the address of the mail server |
| `@` | TXT | `v=spf1 mx -all` |
| `_dmarc` | TXT | `v=DMARC1; p=reject` |

The keys of DKIM and the exact texts are those your mail server shows. The entry back from the address to the name (PTR) is made where the
address was rented, not here.

- **What cannot work is refused**: something beside a `CNAME`, a mail server that is one, a second address for a web address of a
  machine, names below one that was handed on. The last host of a zone keeps it as long as there are records in it.
- A `*` as the first label answers for every name that has nothing of its own.
- With a `CAA` record, name the authority that makes the certificates of your web addresses too, such as `letsencrypt.org`.
- A host whose agent is older than this leaves out the records and the signatures, and answers for web addresses as before: update it
  before you enter anything for DNSSEC.
- [The cloud as text](description.md) has neither zones nor records in it.

### Mail that is only delivered to your server: DANE

Mail servers encrypt what they send each other, but most do not check whom they talk to. With a `TLSA` record you say which certificate your
server has, and those that go by it, kernoid too, deliver to no other one.

1. The zone of the domain that takes mail, and the one its mail server is in, need [the entry for DNSSEC](#signatures-dnssec) above them.
   Without it nobody goes by a `TLSA` record.
2. On the mail server, take the digest of its public key:

   ```sh
   openssl x509 -in cert.pem -noout -pubkey | openssl pkey -pubin -outform DER | openssl dgst -sha256
   ```

3. Add a record `TLSA` with the name `_25._tcp.mail`, for a server `mail`, that says `3 1 1` and the digest.

- **A wrong one is worse than none**: servers that go by it keep the mail and try again, and after some days they give it back.
- **Before the server gets another key**, add the digest of that one as a second record, and wait at least ten minutes. Take the old one out
  when the new key is in use.
- **So the key has to stay when the certificate is renewed.** Many programs make a new one each time. Do not write a `3 1 1` for such a server.
- **kernoid keeps it from 0.13.3 on**, with the certificates it gets by itself; up to 0.13.2 it made a new one at every renewal, so update it
  before you add the record. `kernoid tenant mail-dns <TENANT>` shows the record and says whether what is published fits. Another key
  takes two steps there, `kernoid acme next-key` and `use-next-key` ([how to](https://kernoid.dev/operations/#certificates-from-an-acme-ca)).
  Where something else renews the certificate and kernoid only reads its files, that has to keep the key.
- `2 1 1` names the key of the authority above the certificate instead. It stays when the server's key changes, but the authority may use
  another one at any time: Let's Encrypt does.
- uflosc does not check whether the record and the certificate fit.

**OPEN:** a name server that only has IPv6; another key for a zone that is signed already; signed zones below one that was
handed on (`DS` records of your own); whether a `TLSA` record fits the server.

## Who may do what

| Runs as | What | May |
|---|---|---|
| `uflosc` | the management layer | read and write its own folder; sign the zones of DNS |
| `uflosc-host` | the agent on the host | make machines; start and stop their units and those of their networks, and no others; open their consoles, where it is root with the images of uflosc, but not what controls them |
| `root` | the units that make bridges, cards and the link | read what the agent wrote down, and take nothing that does not parse |
| `uflosc-ways` | Caddy, for the web addresses that lead through this host, and redirects | read the orders of the link, keep the keys of the certificates, listen at ports 80 and 443 |
| `uflosc-ports` | the program that passes on what comes to a port for a machine | read the orders of the link, listen at ports; the firewall opens what it listens at |
| `uflosc-ways` | lego, for the certificate of the designer for [devices](#your-own-devices) | the same; it asks the agent to have one text said in DNS, for that name only |
| `uflosc-names` | Unbound, for the names devices ask for | read the orders of the link, listen at port 53 of an address only devices reach |
| `uflosc-dns` | NSD, for the zones of DNS | read the orders of the link and the keys for fetching zones, listen at port 53 |
| `uflosc-vm` | QEMU | use KVM and its network cards; it sees the folder of its own machine only, and cannot change which networks that is in |
| `uflosc-net` | dnsmasq, one for each network | give addresses and names; read the list of the network's machines |

All machines run as the same user. That is one reason why the hypervisor is not for customers who do not trust each other yet
([Concept](concept.md)).
