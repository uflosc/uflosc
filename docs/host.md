---
title: The agent on a host
nav_order: 5
---

# The agent on a host

`uflosc-host` runs on a computer with [omaflake](https://omaflake.app), macOS or Linux, and makes, starts and stops the
virtual machines the cloud plans there. It asks its cloud every ten seconds and never listens.

**State:** tested against a stand-in for omaflake's service, and on 2026-12-23 with a real omaflake 0.9.7 on one Mac: a
NixOS machine created (its image built first), started, stopped, switched by hand in omaflake – shown, not undone – and
started again. Not tried: a Linux host, more than one host.

**Known gap:** while omaflake builds an image, the progress can stand still for a long time, and a build that hangs looks
the same as a slow one. Cancel it in omaflake; uflosc then shows the reason, and Start asks again.
**OPEN:** a real virtual machine from end to end, and a host with Linux.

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

Place a machine on the host, choose a **recipe** – the ones installed in omaflake there are suggested –, save, and press
**Start**. The first time, omaflake builds the recipe's image if there is none, which can take a long time; the designer
shows how far it is. The machine gets the processors, memory and disk of the plan. It shares no folder with the host and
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
  other virtual machines.
- There is no way to send it a command: the cloud says what should be, the agent knows how.

Who may change machines in the cloud can start them on its hosts, with as much of the host as they ask for. Inviting and
putting out the agent itself needs the role `admin`.

Its key and its list of machines are in `~/.local/state/uflosc-host`, readable by its user only. **Keep the list**
(`machines.json`): without it the agent does not know its machines any more.
