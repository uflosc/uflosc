---
title: The agent in a machine
nav_order: 4
---

# The agent

`uflosc-agent` runs in a virtual machine, makes it known to its cloud and applies the settings the cloud has for it. It
runs as an ordinary user, asks its cloud every 30 seconds and never listens. A small service beside it is root and does one
thing: [the link](#into-its-networks).

## In an omaflake VM

The module `omaflake/uflosc-machine` of [omaflake's catalog](https://github.com/omaflake/catalog), for NixOS and macOS,
brings the agent into a VM of [omaflake](https://omaflake.app). Build a recipe with it, then:

1. Start the server with [an address for agents](server.md#an-address-for-agents).
2. In the designer, select a machine and choose **Invite its agent** under *Agent* – or **Invite a machine** when nothing is selected.
3. Paste the line into the VM's settings in omaflake, under *uflosc machine*.

omaflake tells the agent what the VM is called. A VM invited without a machine becomes the planned one of the same name;
if there is none, it shows up under **Found machines**, from where it can be taken into the plan.

Anywhere else: `uflosc-agent join`, with the invite on standard input, then `uflosc-agent run`. On a NixOS of your own,
`uflosc.machine.enable = true` with `nixosModules.machine` of uflosc's flake does what the module does.

## Into its networks

On a [hypervisor](hypervisor.md), a machine is in the networks of the plan without knowing it. Elsewhere, such as in omaflake, it
links itself to them with WireGuard: put it into a network in the designer, and within a minute it has its address there and reaches
the others by name (`db`, or `db.inside.internal`), and they it.

- **One host has to be reached from everywhere**, a [gateway](hypervisor.md#several-hosts-and-a-gateway) or a hypervisor with an
  address of its own. The machine goes there by itself; nothing has to be opened where it runs. All its traffic with the others
  passes that host, which could read it, even when both are in the same house.
- **It gets into its own networks, where [a rule](api.md#rules) leads, and nowhere else.** The host it goes to sees to that, whatever is
  changed in the machine: no other network, no other host, not the management layer. A machine a rule leads to has a name in it too.
- **What runs it is not asked.** Two machines on one computer may still reach each other on a way of its own, such as omaflake's network,
  whatever the rules say.
- [Web addresses](hypervisor.md#web-addresses) and [ports from outside](hypervisor.md#ports-from-outside) lead to it as well. The machine's own firewall has to let the port in.
- **The private key is made in the machine** and is for root only there. A copy of a machine has the same key and is not let in.
- **The link lives on** without the agent and the management layer, and comes back when the machine restarts, and within half a minute
  when the host it goes to does.
- `uflosc-agent link` does this as root. It takes orders from the agent's folder, and only keys, names and private addresses in them.

On a hypervisor that has the management layer, `uflosc.hypervisor.agentsUrl` says where agents elsewhere reach it.
**OPEN:** the direct way between machines in one house; reaching the management layer through the gateway; IPv6.

## What it sends

The VM's name and its host's name as omaflake has them, the host name, the system and its version, the architecture, the
address it reaches the cloud from, its own version, and the public key of its link. After settings changed: whether they are applied, or why not.
Nothing goes anywhere but to the cloud it joined.

## What the cloud can change

Only what the agent has code for – there is no way to send it a command:

| Setting | What the agent does |
|---|---|
| SSH keys | keeps them in a marked part of `~/.ssh/authorized_keys`; every other line stays |
| the link into its networks | makes it, and keeps the names of the other machines in a marked part of `/etc/hosts` |

Whoever may change machines in the cloud can therefore log in to them. The switch *The cloud may change settings* in the
VM turns this off; the VM is then only known.

## How both know each other

- An **invite** holds the address, the identity of the cloud's key and a secret. It works once, for an hour unless said
  otherwise, and not after a restart of the server. The secret is never sent: the agent proves that it has it.
- The agent makes its own key at the first join and keeps it in `~/.local/state/uflosc-agent`, readable by its user only.
- From then on every message is signed on both sides with Ed25519 **and** ML-DSA-65 (`kernoid-crypt`). The agent believes
  only the cloud of its invite; the cloud refuses reports that are old, repeated or from an agent that was put out.
- A machine's clock may be five minutes off, no more.

Copying a VM copies its agent's key: two copies report as one guest. Give the copy an invite of its own after deleting
`~/.local/state/uflosc-agent` in it. **OPEN:** noticing this by itself.
