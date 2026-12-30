---
title: Design
nav_order: 2.5
---

# Design

How uflosc is meant to work, and why this way. **This page describes the aim;** where it speaks of today, it says so. What is built is in
[Concept](concept.md) and on the pages about each part, what comes next in the [roadmap](roadmap.md), and why uflosc exists at all
in the [whitepaper](https://github.com/uflosc/whitepaper). Points marked **OPEN** are not decided. Most of this page was part of
the whitepaper up to its version 0.10.

## Three ways to connect

| | Hypervisor | Agent | Adapter |
|---|---|---|---|
| **What it is** | uflosc as the system of the machine | a program on an existing system | a translator to another cloud's interface |
| **For** | dedicated servers, mini PCs | a Mac mini, a Linux server, a virtual machine | IONOS, AWS, Google Cloud, Azure and others |
| **Needs** | the whole machine | the right to install a program | a key for the provider's interface |
| **Hardware** | x86-64, arm64 and RISC-V | what the system runs on | the provider's |

A machine with an agent can take one of two parts. It can be a **host** that runs virtual machines, as a Mac mini does with
[omaflake](https://omaflake.app), or it can be managed itself, as a rented virtual machine is. Macs join
through the agent. The hypervisor may follow on Apple silicon if Linux becomes ready for it there, which the Asahi Linux
project works on ([asahilinux.org](https://asahilinux.org)); without that, it will not.

With an adapter, daily work at a provider moves into uflosc: creating, changing and removing machines, networks and disks.
The contract, the invoice and the account itself remain with the provider.

## Where the management layer runs

- **All in one:** one dedicated server runs the hypervisor and the management layer.
- **Apart:** the management layer runs on a small rented virtual machine, while the machines doing the work are virtual
  machines on a MacBook Pro at home, connected through an encrypted private network.
- **Across clouds:** one management layer holds a company's own servers and its accounts at two providers.

These are the same software with the same interface, so growing from the first to the last does not mean starting again.
If the management layer fails, the machines keep running; only changes have to wait.

## A description, not a series of clicks

Machines, networks, disks and rules are written down as one desired state. The visual designer, the command line and the
API all change that same description, and uflosc brings reality in line with it.

Sometimes reality changes first, for example when someone edits a machine directly in a provider's console. uflosc then
**reports the difference and asks**: take the change into the description, or undo it. It does neither silently.

### The journal

A cloud is the sum of its changes. Every change – a new network, a larger disk, another host – is one signed entry in a
journal, and reading the journal from the start gives the current description. This answers who changed what and when, and
it makes a copy of the journal, together with the cloud's key, a complete backup of the description. The disks need backups
of their own.

What is and what should be are kept apart. The journal holds what should be. What is comes from the connections, which
report it regularly. If the two differ and uflosc did not cause it, it reports the difference and asks ([above](#a-description-not-a-series-of-clicks)).

## What every cloud has, and what only one has

Clouds are not the same, and hiding that would only move the surprise to the day of the move. The uflosc protocol
therefore sorts what it describes into three levels:

| Level | Examples | In a move |
|---|---|---|
| **Core** – every connection must support it | virtual machines, images, disks, private networks, firewall rules, SSH keys, export and import | moves along |
| **Optional** – described in one way, offered by some | DNS, public IP addresses, snapshots, load balancers, object storage, Kubernetes, GPUs, live migration | moves along if the destination offers it |
| **Not portable** – a provider's own | AWS Lambda, a provider's own database services | shown before the move |

Every connection states which functions it has, which processor architectures it runs and how much capacity is free. A user
can still choose something that is not portable. The point is to know it at that moment, not years later.

## Connecting a machine

A machine joins with an **invite**, one line that is copied into it. Virtual machines
and hosts join in the same way:

1. The management layer issues an invite. It names the cloud and holds a secret, works once and expires after an hour unless
   set otherwise.
2. The agent makes a key of its own and proves that it has the secret, without sending it.
3. From then on both sides sign every message, with a classical and a post-quantum signature together (Ed25519 and
   ML-DSA-65). Exactly: [The agent](agent.md).

**The agent asks; it does not listen.** It opens the connection to the management layer, so a machine at home needs no open
port and no fixed address. The management layer has to be reachable for its machines, not the other way round.

**Orders are not commands.** An agent has code for a fixed list of tasks and applies the settings for them. There is no way
to send it an arbitrary command. This limits what somebody can do who gains control of the management layer, but it does not
make that harmless: whoever may set SSH keys can log in.

## The hypervisor

On a bare machine uflosc is the system itself: installed from an image, it starts, joins a cloud or founds a new one, and
runs virtual machines. If it also carries the management layer, one server is a whole cloud, and further machines can join
it later.

It is built on two things that exist: KVM, the virtualisation of the Linux kernel, and NixOS as the system around it. NixOS is
itself built from a description, as an environment in uflosc is: the whole system can be updated in one step and set back to
the state before. The goal is that nobody needs to know NixOS to install uflosc: the installer asks a few questions, and
everything else happens in uflosc.

**Three architectures are required: x86-64, arm64 and RISC-V** (decided 2026-12-24). NixOS supports the first two with images of
its own ([download](https://nixos.org/download/)); RISC-V it does not support officially and counts as experimental
([wiki](https://wiki.nixos.org/wiki/RISC-V), read 2026-12-23), so uflosc has to build and test more itself. How far each one is:
[The hypervisor](hypervisor.md).

**OPEN:** how far KVM on RISC-V hardware that can be bought today is ready for daily use. Independent reports describe virtual
machines with KVM on boards with the SpacemiT K3
([Open RISC-V](https://open-riscv.com/blog/kvm-stock-distros-spacemit-k3-ubuntu-fedora.html)); in the official Linux kernel its
support for PCIe, and with it for NVMe disks, was still in review in December 2026
([upstream status](https://github.com/spacemit-com/linux/wiki); both read 2026-12-24).

## Adapters

An adapter does three things: it states what the provider offers, reports what exists there, and carries out orders through
the provider's interface. It runs as a program of its own, apart from the management layer, with only the key for its own
provider. An error in one adapter then does not stop the others, and an adapter can be written in any language.

When an account is connected for the first time, uflosc only reads. It shows what is there, and the user chooses what
becomes part of the description. Everything else stays untouched. A company can therefore start with an account that has
grown over years, without rebuilding it.

## The private network

Virtual machines of one environment should reach each other by name, wherever they run. Between hypervisors this is an
encrypted network between the hosts, built on WireGuard, with the virtual networks of the description on top. The management
layer hands out the addresses and the public keys, but the traffic goes directly between the hosts where possible. It continues when the management
layer is away. Machines on a host with omaflake join by themselves, with WireGuard inside the machine
([Into its networks](agent.md#into-its-networks)).

Two cases need more than that. The first is machines behind home routers, which often cannot reach each other directly. They
need a machine in between. Today this is a gateway, a small rented machine of the same cloud that also takes web addresses and
names of DNS. The connections are encrypted to it and from it, so the gateway itself could read what it passes on. The aim is a
relay that cannot. Every installation of uflosc brings its own. There is no central relay at
falkOSS, so no installation depends on falkOSS, and falkOSS does not learn which machines talk to each other. Connections
through it stop when its machine is down; direct ones do not. Whoever runs
everything at home without an address that can be reached from outside needs a small rented machine for it.

The second case is a provider's own networks: they can be used within that provider, with a gateway to the rest. **OPEN:** the
technique of a relay that cannot read, the gateway to a provider's networks, and the direct way between machines in one house.

## Moving

An export holds the description and the images and disks that belong to it, in common formats that can be read without
uflosc. Anything else would be a lock-in of our own.

An environment fits a destination when capacity, architecture and functions match. A machine built for x86-64, for example,
does not simply run on an arm64 host. uflosc is meant to check this first and then show a plan: what moves, what does not,
how long it takes and, where the provider's prices are known, what it costs.

To move from IONOS to AWS, both accounts are connected through their adapters. The first version of a move includes an
interruption: stop, copy, start, check, then point the names to the new place. The old environment stays until the new one
is confirmed. Public IP addresses usually do not move along, which is why names matter. Where a provider does not hand out a
disk through its interface, an agent inside the virtual machine copies the data.

### Step by step

A company moves an environment of three virtual machines from IONOS to AWS:

1. **Connect.** Both accounts are connected. For planning, a key that can only read is enough, if the provider offers one.
2. **Compare.** uflosc checks what the environment needs against what the destination offers: architecture, sizes, functions,
   free capacity.
3. **Plan.** The plan lists what moves, what is replaced – a public IP address, for example – and what has no equivalent. It
   estimates the interruption and the cost. Nothing has been changed so far.
4. **Prepare.** After approval, networks, firewall rules and empty machines are created at the destination.
5. **Copy.** The machines are stopped and their disks copied through the provider's export. Where that is not possible, only the
   services in the machine are stopped, and an agent inside it copies the data. Checksums show that the copy is complete.
6. **Check.** The machines start at the destination. People, or tests they have written, confirm that everything works.
7. **Switch.** The names are pointed to the new addresses.
8. **Clean up.** The old environment stays, stopped, until someone confirms its removal.

Until step 7, going back means starting the old machines again. After it, new data exists only at the destination, and going
back is a move of its own. uflosc says so before the switch.

A move between a server in the basement and a provider follows the same steps, as does one between two of your own machines.
Shorter interruptions, by copying most of the data while the machines still run, are a later step.

## An open protocol

The aim is a standard that cloud providers support themselves. Standards of this kind have a problem at the start: providers
wait for users, and users wait for providers. Adapters are the way around it, because uflosc is useful with the interfaces
that exist today.

**Compatible means tested.** A public conformance test decides what may call itself compatible with uflosc, for adapters and
providers alike, including falkOSS's own software.

There is related work. The Sovereign European Cloud API (SECA) is an open specification for managing cloud infrastructure,
sponsored by Aruba and IONOS and published under Apache 2.0. Its [README](https://github.com/eu-sovereign-cloud/spec) names
“keeping API control with founding members” as one of its advantages (read 2026-12-30). uflosc plans to support SECA through an adapter, and with it the providers that implement it. A
protocol of our own remains necessary for what uflosc adds, such as machines of one's own, export and moving, and because a
standard for all providers should not be controlled by some of them.

The same has to hold for falkOSS. Changes to the uflosc protocol are to be discussed and decided in public, no provider is
to hold a majority over it, and it is not for sale. In the long run falkOSS aims for a foundation of its own, which would then
be the home of uflosc and its protocol. If there is an independent body that can protect them better, they can pass to it.

## Compared with Cloudpods

[Cloudpods](https://github.com/yunionio/cloudpods) already does a good part of what this page describes. It manages one's own servers and accounts at AWS, Azure,
Google Cloud and many other providers, hides their differences and offers one interface for all of them. This shows that
the approach works, and it would be wrong to present it as new.

In the number of providers and services Cloudpods is far ahead, and uflosc does not try to catch up there. It differs in where
it begins and in what the description of Cloudpods does not name:

- **Europe first.** The public clouds Cloudpods lists are the large American ones and many Chinese ones, but none from Europe. uflosc begins with IONOS, a European provider, and European law gives customers the right to switch that uflosc is meant
  to make practical ([whitepaper](https://github.com/uflosc/whitepaper), chapter 1).
- **A small foundation.** Cloudpods [runs in Kubernetes](https://www.cloudpods.org/en), and
  [its installer](https://github.com/yunionio/ocboot) asks for at least four processor cores and 8 GB of memory. The management layer of uflosc is one program.
- **An open protocol with a conformance test**, which providers can support themselves, instead of one program that knows all
  the others.
- **Moving as a central function**, with a check, a plan and a way back.
- **Machines that keep their own system**, such as a Mac mini with an agent.
- **Approvals that hosts check themselves** ([below](#if-the-management-layer-is-taken-over)).

**OPEN:** a trial of Cloudpods, to confirm these differences in use, and whether its
library for other clouds, CloudMux, can help in building adapters.

## Security

One place to manage everything is also one place to attack. Whoever takes over the management layer reaches every machine and
every provider connected to it. This section says how uflosc is meant to limit that, and where the limits are.

### Keys of providers

The rules adapters are to be built by:

- **As few rights as possible.** Every adapter states which rights it needs and for what, and brings a template for the
  provider's rights system. A key that can only read is enough to look around and to plan a move. If a provider offers only
  full access, uflosc says so before the key is entered.
- **Kept encrypted, never shown.** Keys of providers are encrypted where they are stored. They can be replaced but not read
  back, and they never appear in an export, in the journal or in the interface.
- **One adapter, one key.** An adapter runs as a program of its own, receives only the key of its own provider and may
  connect only to that provider.
- **Known adapters.** Anyone can write an adapter, so an installation has to be a deliberate choice: adapters are signed,
  their version is fixed, and an update that asks for more rights has to be approved again.

After a restart, the management layer can continue on its own or wait until somebody unlocks the keys. Continuing is the
default, because a cloud should not stand still at night. Where the hardware has a security chip (TPM), the keys are bound to
it, so that a copied disk is not enough to read them. Unlocking by hand is available for those who need more. In both cases
the machines keep running.

### People

People sign in through kernoid, another falkOSS project, or on the computer the management layer runs on. Three roles exist
today: a **viewer** sees the cloud, an **operator** also changes networks and machines, and an **admin** also changes hosts
and decides which agents belong to it. Rights for single networks or environments are planned.

Also planned: some actions need a confirmation that names what will happen – deleting data, carrying out a move, and anything
above a cost limit. Teams can require a second person for them.

### The journal as evidence

The entries of the journal are signed and linked to each other. A changed entry, or one missing in the middle, is noticed when
the journal is read. Two limits remain today:

- **All entries are signed with the key of the cloud.** The journal names the person who made a change, but it is the
  management layer that says so.
- **A shortened journal** looks like an older one. Noticing this needs a copy, or a signed state, kept somewhere else.

### If the management layer is taken over

An attacker who controls the running management layer can do what it is allowed to do. Confirmations do not stop them, because
the same management layer asks for them. What limits the damage is outside it: narrow rights at the provider, agents that only
know a fixed list of tasks, and backups that the management layer cannot delete.

The goal goes further for the hypervisor and for agents on hosts: **they check approvals themselves.** People sign risky
actions with keys of their own, and a host deletes a disk only if it sees the signatures its rules ask for. A management layer
that has been taken over can then no longer order this alone. plektaro, the forge of falkOSS, follows the same idea for
deployments. For a provider's cloud this does not work in the same way, since the provider only checks its own key. The approvals
are not part of the first prototype. **OPEN:** how people keep these keys, and what happens when one is lost.

### Who shares a machine

uflosc is at first for machines whose users trust each other: a household, an association, a company. A provider that rents to
strangers needs much more, such as strict separation of virtual machines, networks and storage, limits for each customer, and
quick updates when a flaw in the virtualisation becomes known. This is a goal, and until it has been built and independently
reviewed, uflosc should not be used for it.

### What uflosc protects against, and what it does not

| Situation | Protection |
|---|---|
| Somebody reads or changes messages between agent and cloud | changes are noticed, since both sides sign (exists); against reading, TLS or the private network is needed |
| A lost or stolen invite | works once and expires (exists); an agent that should not be there can be put out |
| A broken or malicious adapter | reaches only its own provider, with the rights of its key (planned) |
| A stolen disk of the management layer | keys encrypted and bound to the hardware (planned); today the key of the cloud lies in a file that only its user can read |
| A management layer that has been taken over | damage limited, not prevented (see [above](#if-the-management-layer-is-taken-over)) |
| A provider that reads the machines it hosts | none by uflosc; whoever runs the hardware has to be trusted |
| Flaws in uflosc itself | a reporting address, tests and an independent review before the first stable version – **OPEN:** who pays for the review |

## Later: the network at home

Whoever runs machines at home or in a small office also runs a network there: a router, Wi-Fi, a printer, cameras, sensors,
a heating control. Systems such as UniFi show how convenient it is to see all of it in one place. uflosc is to offer this too,
as free software and for devices of different makers. **This is a goal for later; the cloud comes first.** The goal, and that
uflosc is the router itself, are decided (2026-12-24); the rest of this section is a proposal.

- **uflosc as the router.** A machine with uflosc connects the home to the internet and keeps its networks apart, for example
  one for people, one for guests and one for devices that should not reach the others. The system is the one the hypervisor uses,
  NixOS, so there is one interface and one way to update and to go back. It can run next to virtual machines or on a small computer
  of its own.
- **Wi-Fi and existing devices through adapters.** Access points with OpenWrt or from UniFi keep their own system. An adapter
  gives them the names, passwords and networks of the description.
- **Sensors through the agent.** A sensor on the pins of a Raspberry Pi, for example, is read by the agent there, and its values
  appear in the management layer. At first the agent only reads. Switching something is an order, and for orders the fixed list of
  tasks applies ([below](#connecting-a-machine)).
- **Smart home and cameras with what exists.** Programs such as Home Assistant and Frigate already know a great many devices. uflosc
  does not write them again; it runs them as virtual machines and keeps the devices in a network of their own.

In the protocol all of this belongs to the optional level ([above](#what-every-cloud-has-and-what-only-one-has)): a cloud provider does not need to know what a sensor
is.

A home is also more private than a server. Pictures of cameras and values of sensors stay in the user's own installation, and
nothing in it needs a service of falkOSS. A router faces the internet directly, and a mistake in it exposes everything
behind it. uflosc should therefore first be used behind an existing router, and take its place only after an independent review.

**OPEN:** which small computers are suitable, the Raspberry Pi 5 among them; how long values of sensors are kept.
