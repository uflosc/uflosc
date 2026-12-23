---
title: Concept
nav_order: 2
---

# Concept

Status: **draft**, 2026-12-23. The vision, the security, the comparison with other software and the roadmap are in the
[whitepaper](https://github.com/uflosc/whitepaper); this page says how the software is built and how far it is. What exists is
marked **built**; points marked **OPEN** are not decided. Where the two differ, the whitepaper counts.

## The parts

One **management layer** holds one description of what should run. Machines and clouds connect to it in three ways: with the
hypervisor, with an agent or through an adapter.

| Part | Runs on | Does | State |
|---|---|---|---|
| **Management layer** | anywhere the machines can reach it, also on one of them | holds the description, the designer and the API | **built**, as far as planning goes |
| **Agent in a virtual machine** | a virtual machine, wherever it runs | makes the machine known and applies its settings | **built**, for SSH keys |
| **Agent on a host** | a system that already exists, such as macOS or Linux | runs virtual machines there, first with [omaflake](https://omaflake.app) | **begun**: [makes, starts and stops them](host.md) |
| **Hypervisor** | a machine of its own, bare metal | is the system of the machine and runs its virtual machines | **begun**: [runs](hypervisor.md) on one bare machine so far |
| **Adapter** | beside the management layer, as a program of its own | translates to the interface of another cloud, first IONOS | planned, after the hypervisor |

The management layer already plans for hosts with omaflake and with the hypervisor: a host says which (`driver`). The agent on
a host and the same part inside the hypervisor are to speak the protocol the agent in a virtual machine speaks today.

## Building blocks

| Part | How |
|---|---|
| Agent on a host | **begun**, `uflosc-host`: Rust, one per machine; it drives [omaflake](https://omaflake.app) through its API (below), which runs NixOS guests on Linux (QEMU with KVM) and NixOS and macOS guests on Apple Silicon |
| Hypervisor | **begun**: NixOS with KVM, QEMU driven by `uflosc-host` itself; x86-64 first, then arm64, later RISC-V. It can carry the management layer, so that one machine is a whole cloud |
| Adapters | planned: one program per provider, with only the key of its own provider |
| Network | on one hypervisor: a bridge for every network of the plan; between hosts WireGuard, with a gateway of one's own where hosts cannot reach each other – **built** |
| State | signed events on the log of `kernoid-base`, one key per cloud – **built**; agents work towards the desired state. If reality differs, uflosc reports it and asks (planned) |
| Sign-in and rights | [kernoid](https://github.com/kernoid) (`kernoid-auth`), with the roles viewer, operator and admin – **built**; finer rights per network or project: `kernoid-access`, **OPEN** |
| Agent in the machine | asks, never listens; signed on both sides (Ed25519 and ML-DSA-65) – **built**, see [The agent](agent.md) |
| Kubernetes | planned: k3s on NixOS machines – after the first prototype |

The protocol between the management layer and everything it connects to is to become an open one, with a conformance test.
Today `uflosc-protocol` covers the agent in a virtual machine and the one on a host. SECA is to be supported through an adapter, not used as the
base; the reasons are in the whitepaper, section 3.6.

## First prototype

The hosts run [omaflake](https://github.com/omaflake/omaflake), which already builds, starts, exports and imports the
virtual machines. uflosc adds what makes them one cloud: placement, a shared state and a private network.

| Machine | Host | Virtual machines |
|---|---|---|
| Mini PC (AMD, x86-64) | Linux with KVM | NixOS x86-64 |
| Mac mini or MacBook Pro (Apple Silicon) | macOS | NixOS arm64 and macOS arm64 |

1. `ufl join` adds a machine to the cloud.
2. `ufl vm create` starts a virtual machine on a host that fits its system and architecture.
3. The three virtual machines reach each other over a private network, by name.
4. `ufl vm move` takes a virtual machine **with its data** to another host of the same kind.

Done when the first three steps work on both machines and step 4 works between two hosts of the same kind, covered by
an automated test. Moving means: stop, export, copy, import, start. An x86-64 machine cannot move to an arm64 host, so step 4
needs a second host: **OPEN** which one (for the arm64 machines, a Mac mini and a MacBook Pro together would do).

**OPEN:** how the private network between hosts is built. omaflake connects virtual machines on one host only. It will be
WireGuard (decided 2026-12-23). On a hypervisor it runs on the host (built, [The hypervisor](hypervisor.md)). The proposal with omaflake: inside the virtual machines, set up by the
module that brings the agent, for NixOS and macOS alike. That has not been tried yet.

The hypervisor was taken up before the prototype is done (decided 2026-12-23): one machine with everything on it is the first
case. Not in the prototype: adapters, a move to a separate uflosc installation, rented servers, Kubernetes,
billing, separation of untrusted customers.

### How the agent on a host drives omaflake

Through **omaflake's API**, not through its command line (decided 2026-12-23): the service `omaf serve --socket` speaks JSON-RPC
on a Unix socket, the same on macOS and Linux. Its client crate, `omaflake-sdk`, cannot be used yet: up to 0.9.7 it asks for
exactly serde 1.0.229, which was withdrawn from crates.io; until that changes, `uflosc-host` speaks the protocol itself. It creates, starts, stops, exports and imports virtual machines and reports when one changes; omaflake's own
interfaces show the same state. The [API](https://omaflake.dev/api/) as of omaflake 0.9.7 leads to these rules and tasks:

- **Only its own machines** – built. The socket reaches every virtual machine of the user, private ones included. The agent
  keeps a list of what it created and touches nothing else.
- **A recipe in the description** – built. omaflake creates a virtual machine from an image; a recipe fits better than a fixed
  image, because every host can build its own from it. Memory is whole gigabytes there; other sizes are refused.
- **Every wish once** – built. What changes outside of uflosc afterwards is shown, not undone.
- **The invite comes along** – next. Values for a module can be given when a virtual machine is created, so the agent in it can join
  without anybody pasting a line.
- **Moving** – later. omaflake exports a stopped virtual machine and imports it elsewhere; uflosc copies the package between the
  hosts and removes the original only when the copy runs.
- **Starting without a login.** On macOS the service starts when its user logs in. **OPEN:** a host nobody logs in to.

The first step, one host, is built: create, start and stop a planned virtual machine. Tried with a real one on one Mac. **OPEN:** a Linux
host.
The network of omaflake's hosts and moving follow.

## Known risks

- **Untrusted customers** need much stronger isolation than your own machines. Until that is designed and reviewed,
  uflosc is for machines whose users trust each other.
- **Storage** decides whether moving works well; replication between hosts is **OPEN**.
- **omaflake** is made for one person's computer, not for servers. Larger hosts are what the hypervisor is
  for; it uses no part of omaflake.
- **macOS guests** are limited by Apple's licence terms; what is allowed for providers is **OPEN**.
