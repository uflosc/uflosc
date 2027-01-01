---
title: The agent on a host
nav_order: 5.5
---

# The agent on a host

This page is about a computer with omaflake; on a machine of its own the same agent is part of [the hypervisor](hypervisor.md).

`uflosc-host` runs on a computer with [omaflake](https://omaflake.app), macOS or Linux, and makes, starts and stops the
virtual machines the cloud plans there. It asks its cloud every ten seconds and never listens.

**State:** tested against a stand-in for omaflake's service, and on 2026-12-23 with a real omaflake 0.9.7 on one Mac: a
NixOS machine created (its image built first), started, stopped, switched by hand in omaflake – shown, not undone – and
started again. Not tried: a Linux host, more than one host.

**OPEN:** noticing by itself that a build hangs. The designer shows how long it has been quiet (below); whether that is
too long, a person decides.

## Joining

1. Start the server with [an address for agents](server.md#an-address-for-agents).
2. In the designer, add the host, select it and choose **Invite its agent**.
3. On the host, as the user omaflake belongs to:

```sh
uflosc-host join     # paste the line, then Ctrl-D
uflosc-host run
```

The invite works once, for an hour. Setting the agent up as a service of the system is still to come (**OPEN**).

## Starting a machine

Place a machine on the host, choose a recipe under *Made from* – the ones installed in omaflake there are suggested –, save, and press
**Start**. The first time, omaflake builds the recipe's image if there is none, which can take a long time; the designer
shows how far it is, the packages done, the last line of the log and since when nothing new came.

A build that hangs looks much like a slow one. After two minutes without news the designer points it out, but evaluating
the recipe, writing the disk image and copying it can be quiet for longer. If it stays quiet, cancel the build in omaflake;
uflosc then shows the reason, and Start asks again.

The machine gets the processors, memory and disk of the plan. It shares no folder with the host and
gets no microphone, camera or clipboard, whatever the recipe says.

- **Every press counts once.** If a machine is switched on or off in omaflake afterwards, or its host restarts, the
  designer shows the difference and changes nothing. Press Start or Stop again to have it your way.
- **A new size** counts from the next start. A disk only grows.
- **Host, system and recipe stay** once a machine was started: its data is on that host. Moving comes later.
- **Memory** is whole GiB with omaflake.

## What it may do

- It touches only machines it made. It knows them by the ID omaflake gave them, not by their name; a virtual machine of the
  same name that is not its own is left alone, and the start is refused.
- It never deletes. A machine taken out of the plan is stopped once and stays in omaflake with its data.
- It uses only recipes that are installed already and fetches none.
- It tells the cloud about the host's system, omaflake's version, the installed recipes and its own machines – not about
  other virtual machines. While it builds an image, the last line of the build's log goes with it; everyone who may see the
  cloud sees that line, and it can name paths and packages. In everything it says about omaflake, the agent writes `~` for
  the home folder: its path would tell the user's name.
- There is no way to send it a command: the cloud says what should be, the agent knows how.

Who may change machines in the cloud can start them on its hosts, with as much of the host as they ask for. Inviting and
putting out the agent itself needs the role `admin`.

Its key and its list of machines are in `~/.local/state/uflosc-host`, readable by its user only. **Keep the list**
(`machines.json`): without it the agent does not know its machines any more.
