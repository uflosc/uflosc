---
title: Concept
nav_order: 2
---

# Concept

Status: **draft**, 2026-12-23. Nothing here is built yet; points marked **OPEN** are not decided.

## Goal

uflosc turns the machines you have – a Mac mini, a PC, a rented server – into one cloud. The same software is meant to
run at home, in a company and at a provider, so that administrators can move from one cloud to another without
starting over.

## Principles

1. **Any hardware.** Machines are rented or owned as bare metal or plain virtual machines; everything above that is
   uflosc. Planned: x86-64 and arm64 on Linux, Apple Silicon on macOS. RISC-V: **OPEN**.
2. **The environment is a description.** Machines, networks, DNS and rights are one desired state. The command line, the
   terminal interface, the API and the visual designer all read and change that same state.
3. **Moving is a feature.** An environment can be exported with its images and volumes and imported elsewhere.
4. **Compatible means tested.** A public conformance test decides what may call itself compatible with uflosc.
5. **One edition.** A provider runs the same software as everyone else.

## Building blocks (proposed)

| Part | Proposal |
|---|---|
| Host agent | Rust, one per machine; it drives [omaflake](https://omaflake.app), which runs NixOS guests on Linux (QEMU with KVM) and NixOS and macOS guests on Apple Silicon |
| Network | a WireGuard mesh between the machines, virtual networks on top |
| State | signed events on `kernoid-log`; agents work towards the desired state |
| Sign-in and rights | [kernoid](https://github.com/kernoid) |
| Kubernetes | k3s on NixOS machines – after the first prototype |

**OPEN:** before defining an interface of our own, check SECA and the interfaces of Incus and OpenNebula.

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

**OPEN:** the way into the private network for macOS guests, and whether uflosc drives omaflake through its command line
or its API.

Not in the prototype: a move to a separate uflosc installation, rented servers, the visual designer, Kubernetes,
billing, separation of untrusted customers.

## Known risks

- **Untrusted customers** need much stronger isolation than your own machines. Until that is designed and reviewed,
  uflosc is for machines whose users trust each other.
- **Storage** decides whether moving works well; replication between hosts is **OPEN**.
- **omaflake** is made for one person's computer, not for servers. Whether it stays the base for larger hosts is **OPEN**.
- **macOS guests** are limited by Apple's licence terms; what is allowed for providers is **OPEN**.
