---
title: The cloud as text
nav_order: 7
---

# The cloud as text

`uflosc describe` prints the cloud as it is planned, in TOML – to read, and to keep in Git:

```sh
uflosc describe > cloud.toml
```

It asks a running management layer, `http://127.0.0.1:18110` unless `--server` says otherwise, and changes nothing. `--json` gives
the same in JSON. `uflosc preview` shows [what a changed text would do](#what-would-change). `uflosc apply` [makes it the plan](#making-it-the-plan).

```toml
uflosc = 1

[network.inside]
cidr = "10.10.0.0/24"
closed = true
outside = "internet"

[vm.web]
system = "nixos"
arch = "x86_64"
cpus = 2
memory = "2 GiB"
disk = "20 GiB"
recipe = "omaflake.nixos.neovim-minimal"
host = "metal"
running = true
networks = [{ name = "inside", ip = "10.10.0.2" }]

[[vm.web.address]]
name = "www.example.org"
port = 8080
through = "gate"

[[vm.web.port]]
outside = 2222
inside = 22
through = "gate"

[[rule]]
from = "vm.web"
to = "network.inside"
allow = ["tcp/5432", "udp/6000-6010", "ping"]
note = "the shop"

[[redirect]]
names = ["example.org"]
to = "https://www.example.org"
through = "gate"
```

- **Names, not ids.** A rule says `vm.` or `network.` before the name, because one of each may have the same.
- **The same cloud gives the same text**, sorted by name: `git diff` shows changes only.
- **`running` is what was asked for last**, not whether the machine runs now. It is missing for one that was never started.
- **The first network of a machine counts** for its web addresses and ports from outside, and for its ways into other networks and outside.
- **`proxy = true`** at a port has its host [say who connects](hypervisor.md#ports-from-outside). It is missing where that is off.
- **A [redirect](hypervisor.md#redirects)** keeps the path and is temporary unless it says `path = false` or `permanent = true`.
- **`leaves_through`** names the host a machine [leaves for the internet through](hypervisor.md#leaving-through-another-host). It is missing where that is its own.
- **`uflosc = 1`** is the version of the format. It may still change.

Hosts are only named, with their DNS zones and the records in them left out; agents, their keys and the places in the designer are not in it either. So the text is not a
backup of the cloud: that is [its folder](server.md). It holds no secrets, but the comment of an SSH key often names a
person – think of that before you publish it.

A management layer with a login wants [`uflosc login`](server.md#at-a-command-line) first, or a service account.

## Writing one

- **What is not in the text is gone:** the text says all networks, machines, rules and redirects there are. Start with what `uflosc describe`
  prints.
- **A slip is an error**, with its line. Everything that is wrong is said at once.
- **`closed` left out** means `false`, `outside` left out means `internet` – whatever the cloud has now.
- **Addresses left out** stay as they are; something new gets the next free ones. `networks = ["inside"]` is enough.
- **`running` left out** leaves the machine as it is.
- **A new name** needs a word about the old one. Otherwise it is another machine, a new and empty one:

  ```toml
  [vm.www]
  was = "web"
  ```

  Once it has its new name, the line means nothing and can go. Networks have it, too.
- **Rules have no name.** One that goes the same way, from and to the same, is taken for the same. So is a redirect that has one of its names.

## What would change

```sh
uflosc preview cloud.toml
```

```text
2 changes

~ network.back
    closed    false → true

~ vm.web
    memory    1536 MiB → 2 GiB
    ! what is new counts from its next start from uflosc

No longer reached:
    vm.web → vm.db: tcp/22

Not as planned today, and left as it is:
    vm.db: should run, and is off

Preview 7c1e90ab52d4
```

The management layer works it out and changes nothing. After `!` stands what follows. A machine that was switched by hand is only
mentioned: the text asks for what was asked for already.

It refuses what cannot be: a smaller disk, or another host, system, architecture or recipe for a machine that is on its host already.

The command ends with 0 if nothing would change, with 2 if something would, and with 1 if something is wrong – for scripts. `--json`
gives all of it to programs, `-` instead of a file reads the standard input.

## Making it the plan

```sh
uflosc apply cloud.toml
```

It shows the preview, asks, and makes the text the plan.

- **All or nothing.** The changes are one entry of the journal.
- **Only what was shown.** The code at the end of a preview stands for these changes of the cloud as it is. If somebody changed the cloud or the
  text meanwhile, nothing is applied. For scripts, `--preview <code>` takes the place of the question.
- **Machines go by their names only:** `--remove db`. Its host stops the machine and keeps its data. Networks and rules
  need no such word.
- **Applying twice** does nothing the second time. If the plan was changed meanwhile and the text says the same, that is written down, for [the
  designer](#in-the-designer).
- **`--start db`** asks a machine again to run that was switched off by hand.
- **`--wait`** waits until the hosts that are heard from have started and stopped what they should and have taken up the rules, and says
  what did not work. Without a number it gives up after 600 seconds; the hosts go on.

The plan changes at once, the hosts follow within seconds, each by itself. There is no way back by itself either: apply the older text. A
machine that was removed comes back that way as a new, empty one.

The command ends with 0 if the text is the plan now, else with 1; with `--wait`, 0 also means that the hosts have done their part.

## In the designer

On the page *Overview*, **Download as text** saves the plan as `cloud.toml`, the same text as `uflosc describe`. **Compare with a text** takes such a file, in TOML or JSON;
or drop it anywhere on the page. Nothing is changed by that: the designer draws the cloud as it would be, with `+` for what is new, `~` for what
changes and `−` for what goes, and lists beside it what `uflosc preview` says.

**Apply** makes it the plan, for an operator or admin. It asks for a tick at every machine that would go. If somebody changes the cloud meanwhile, it
says so and applies nothing until you have looked at what the text does now. The file is read once: after changing it, choose it
again.

**Changes**, in the bar at the bottom, lists what is different since a text was last applied, in the designer or another way, and *Show them in the designer* draws it: what the text you
keep does not say yet. Applied again as it is, it would go back to what it says – and a machine that has another name since would be a new,
empty one. To keep the changes, download the plan, put it in the place of your text and apply that. It
changes nothing any more, and from then on the designer counts anew. Hosts and the places of things are in no text, so they do not count. Before the
first text is applied there is nothing to compare with, and *Changes* says so.

## In CI

With [a service account](server.md#programs-such-as-ci) in the environment, a pull request shows what it would change:

```sh
uflosc preview cloud.toml           # 0: nothing, 2: something, 1: a mistake
```

and what was merged is applied – only what a preview has shown, so put its code where the next step finds it:

```sh
uflosc apply cloud.toml --preview 7c1e90ab52d4 --wait
```

The management layer has to be within reach of the CI. A role `viewer` is enough for the preview; give a pull request of
somebody else no account that may apply.

**A version of uflosc from before cannot open a journal with such an entry**, so an update cannot be taken back to one that does not know them.
