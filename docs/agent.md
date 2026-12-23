---
title: The agent in a machine
nav_order: 4
---

# The agent

`uflosc-agent` runs in a virtual machine, makes it known to its cloud and applies the settings the cloud has for it. It
runs as an ordinary user, asks its cloud every 30 seconds and never listens.

## In an omaflake VM

The module `omaflake/uflosc-machine` of [omaflake's catalog](https://github.com/omaflake/catalog), for NixOS and macOS,
brings the agent into a VM of [omaflake](https://omaflake.app). Build a recipe with it, then:

1. Start the server with [an address for agents](server.md#an-address-for-agents).
2. In the designer, select a machine and choose **Invite its agent** – or **Invite a machine** when nothing is selected.
3. Paste the line into the VM's settings in omaflake, under *uflosc machine*.

omaflake tells the agent what the VM is called. A VM invited without a machine becomes the planned one of the same name;
if there is none, it shows up under **Found machines**, from where it can be taken into the plan.

Anywhere else: `uflosc-agent join`, with the invite on standard input, then `uflosc-agent run`.

## What it sends

The VM's name and its host's name as omaflake has them, the host name, the system and its version, the architecture, the
address it reaches the cloud from, and its own version. After settings changed: whether they are applied, or why not.
Nothing goes anywhere but to the cloud it joined.

## What the cloud can change

Only what the agent has code for – there is no way to send it a command:

| Setting | What the agent does |
|---|---|
| SSH keys | keeps them in a marked part of `~/.ssh/authorized_keys`; every other line stays |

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
