---
title: Roadmap
nav_order: 2.7
---

# Roadmap

The order in which uflosc is to grow towards what the [whitepaper](https://github.com/uflosc/whitepaper) describes. It has no dates
and is not a promise. What exists is in [Concept](concept.md) and, release by release, in the
[changelog](https://github.com/uflosc/uflosc/blob/main/CHANGELOG.md).

The first user of uflosc is falkOSS itself. The first goal is that falkOSS runs its own cloud with it, on its own machines;
after that, together with IONOS.

1. **Prototype.** Two machines with omaflake and an agent on each host, three virtual machines, one private network, one move
   with data ([First prototype](concept.md#first-prototype)). Begun.
2. **Hypervisor.** uflosc runs directly on a server, with the management layer on the same machine if wanted, on x86-64, arm64 and
   RISC-V. All three are required. Begun: it runs on one x86-64 machine; arm64 and RISC-V are tried in emulated computers only
   ([The hypervisor](hypervisor.md)).
3. **falkOSS runs on it.** The services of falkOSS move to its own uflosc cloud, one after the other, beginning with those that
   may fail. Backups and a tested way back come first.
4. **IONOS.** The first adapter: at first it only reads, then it manages. falkOSS's own machines and its account at IONOS
   become one cloud.
5. **Moving.** Environments move between own hardware and IONOS in both directions, with a check, a plan and a way back.
6. **Protocol 1.0.** A second adapter, for another European provider or for SECA, shows whether the protocol holds beyond one
   cloud. Then it is fixed, together with its conformance test.
7. **Providers.** Separation of customers who do not trust each other, limits for each of them, and an independent review.
8. **The network at home.** uflosc as a router with separate networks, then sensors, Wi-Fi through adapters, smart home and
   cameras ([Design](design.md#later-the-network-at-home)).

The protocol grows from the first step on and is published as a draft along the way. Step 3 decides whether uflosc is good
enough: software that falkOSS does not trust with its own services is not ready for others.
