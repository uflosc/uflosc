---
title: Home
nav_order: 1
---

# uflosc

**One way to run every machine and every cloud.** A [falkOSS](https://falkoss.org) project – everything included, no telemetry.

uflosc is cloud software for everyone: it is meant to turn your own machines and rented servers into one cloud with
virtual machines, networks and DNS – the same at home and at a provider, so that moving between clouds stays easy.

uflosc is at its beginning. What there is: the **management layer** – a designer in the browser for networks, virtual
machines and hosts, drawn or as lists, the API behind it, sign-in with [kernoid](https://github.com/kernoid) – and an **agent** that makes
running virtual machines known to it. A second agent runs on a **host** with omaflake and makes, starts and stops the
planned machines there; it is new and tried with one real machine so far. As the **hypervisor**, uflosc runs them itself; so far
that is tried on one machine. It also builds the planned networks, also across hosts with WireGuard; that is tested in virtual machines only. A gateway gives machines web addresses with certificates, and answers for them in DNS.

- [Concept](concept.md) – the parts, how they are built and how far they are
- [Design](design.md) – how uflosc is meant to work, its security, and why this way
- [Roadmap](roadmap.md) – what comes in which order
- [The server](server.md) – running the management layer, with a login
- [The agent on a host](host.md) – makes, starts and stops machines with omaflake
- [The hypervisor](hypervisor.md) – a machine of its own as a whole cloud; begun
- [The agent](agent.md) – what runs in a virtual machine, and what it can do
- [The cloud as text](description.md) – to keep in Git, compare and apply; also in the designer
- [The API](api.md)
