# Changelog

What changes from release to release, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), the versions [Semantic Versioning](https://semver.org) – before
1.0 a minor version (0.2) may break things, and says here what to do.

## [Unreleased]

- **Before you go back to 0.3.0, leave no names of your own for name servers.** 0.3.0 opens the journal, but does not know them: the zone names
  `ns`, `ns2` and so on again, whatever is entered above it, and a host that is saved there loses them.
- **Once somebody was allowed to fetch a zone, 0.3.0 does not open the journal any more**, also after they were taken out. Before you try it, back up
  the folder of the cloud if you may want to go back.
- **Once somebody opened a console, or consoles were switched off, 0.3.0 does not open the journal any more** either.
- **In Rust,** `Machine` and `HostReport` in `uflosc-protocol` have `console` and `consoles`, `Cloud` and `Change`
  in `uflosc-core` what belongs to them, and `Hypervisor` in `uflosc-host` has `sockets`.
- **Once a name was redirected, 0.3.0 does not open the journal any more** either, also after the redirect was taken out.
- **A text of the cloud says all redirects too.** One from before has none: applied, it takes them out, as its preview says.
- **In Rust,** `LinkOrders` in `uflosc-protocol` and `Cloud` in `uflosc-core` have a new field, `redirects`, and `Description` has `redirect`; `Change` and
  `DomainError` have new cases.
- **In Rust,** `Zone` in `uflosc-protocol` has a new field, `transfers`, and `HostReport` has `receiving` and `serials`.
- **0.3.0 does not know that the address of a host changes** and takes the endpoint in the plan for good; a host that is saved there forgets it.
- **The same goes for a zone that was fetched from elsewhere:** 0.3.0 does not open the journal after that.
- **And for names whose address a device reports,** and the place for that.
- **In Rust,** `LinkOrders` and `HostReport` in `uflosc-protocol` have a new field, `copies`, and `LinkOrders` has `updates`. `Listen` in `uflosc-api` has
  `updates` too: `None` is as before.
- **In Rust,** `Host` in `uflosc-core` has new fields, `name_servers` and `changing`. Whoever makes one writes
  `name_servers: BTreeMap::new(), changing: None`. `HostReport` in `uflosc-protocol` has `here`, `seen` and `tried`, and `LinkOrders` has `changing`, `watched` and `tries`.
  Both have one more for what providers elsewhere are told: `told` and `announcements`.
- **Once devices of people were let in, 0.3.0 does not open the journal any more**, also after they were put out.
- **In Rust,** `Cloud` in `uflosc-core` has `vpn` and `devices`, and `Side` has a new case, `Device`. `LinkOrders` in `uflosc-protocol` has `devices` and
  `designer`, `HostFacts` has `takes_devices` and `HostReport` has `challenge`.
- **`10.202.0.0/16` is for devices now:** a new network cannot have addresses from it.
- **Once a machine left through another host, 0.3.0 lets it out at home again**, and a machine that is saved there forgets it.
- **In Rust,** `Vm` in `uflosc-core` has a new field, `leaves_through`, `LinkOrders` in `uflosc-protocol` has `leaving` and `let_out`, and `HostFacts` has `lets_out`.

### Added

- **Your own devices reach the designer through a gateway** ([Hypervisor](docs/hypervisor.md#your-own-devices)), with the ordinary WireGuard, under a name that has an
  address for them alone and a certificate made over DNS. They reach nothing else until a rule says so, and it needs a login. The page *Devices* in the
  designer adds them and takes them out again: the private key is made in the browser, never reaches uflosc and is shown once, as a QR code for phones and
  as a file with the steps for macOS, Linux and Windows. At a command line `uflosc vpn`, `enroll` and `revoke`, in the API `/vpn` and `/devices`. Needs the
  agents of this version.
- **Names of your own for the name servers of a zone**, such as `ns1` and `ns2`, also several for one host
  ([DNS](docs/hypervisor.md#names-of-your-own-for-the-name-servers)): some registrars only take two name servers or more. Zones without them
  stay as they are, and so does the key for DNSSEC. Hosts from 0.2.0 on need no update for it.
- **Name servers elsewhere** beside your hosts ([DNS](docs/hypervisor.md#name-servers-elsewhere)): a record `NS` at the zone itself. The management
  layer asks them whether they answer with its signatures, and the entry for DNSSEC is only shown once they do. In the API, a zone has a new
  field, `foreign`, and its `ds` and `dnskey` are missing until then.
- **The console of a machine in the browser**, and through the API ([Hypervisor](docs/hypervisor.md#the-console-of-a-machine)): its serial line, also when its network is broken, for
  administrators only. It opens from the designer, the list, the properties of a machine, the search, or with `console web` in the terminal, each in a tab of its own there. It can be switched off for the cloud and for one machine. Needs the agent of this version on the host and one new start of the machine.
  From the first time it is opened the host's journal gets nothing more of what this machine writes, until its next start.
- **Images of `uflosc.lib.guest` are logged in as root on their serial line**, and there only: that is what makes the console useful. SSH still takes nothing but
  keys. Machines that are there already keep their system until you update them, and ask for a name there. Whoever lets others reach the serial line of such an image should read
  [what that means](docs/hypervisor.md#the-console-of-a-machine).
- **Others can fetch a zone** from your hosts and are told when it changes, with a key (TSIG) that uflosc makes or takes over
  ([DNS](docs/hypervisor.md#letting-others-fetch-a-zone)); in the API `/transfers`. Nobody may unless you name them. Needs the agents of this version.
- **Your hosts can answer for zones that are managed elsewhere** ([DNS](docs/hypervisor.md#zones-managed-elsewhere)): they fetch them, with a key (TSIG),
  and go on with them while the other side is away. In the designer on the page *Domains*, in the API `/copies`, with how every host is doing. Needs the agents of this version.
- **Names for addresses that change** ([DynDNS](docs/hypervisor.md#names-for-changing-addresses-dyndns)): a router or a server at home reports its address with an
  access of its own, as with other providers (`dyndns2`), and a name in your zone leads there. From outside, a host answers that one request and
  nothing else. In the designer *+ DynDNS name* on the page *Domains*, in the API `/dynamics` and `/updates`, with `POST /updates/check` to look at once where that place leads. Needs the agent of this version on that host.
- **Hosts whose address changes** ([DNS](docs/hypervisor.md#a-host-whose-address-changes)): web addresses, zones and links follow them. The host itself and the
  other hosts say where it is; nobody else is asked unless you enter a service for it. In the designer and the API, a host says so itself; there it has `changing` and `address_service`, and
  the cloud says where they are (`changing`). Needs the agents of this version.
- **Such a host can tell providers elsewhere** where it is ([DNS](docs/hypervisor.md#telling-providers-elsewhere)): over the web (`dyndns2`) or by an update of
  DNS with a key (RFC 2136). In the designer *Providers* at the host, in the API `/announcements`. 0.3.0 does not open the journal after that.
- **Redirects:** one or several names lead to a web address elsewhere, such as `example.org` and `www.example.org` to `https://www.example.com`, with
  certificates and their entries in DNS ([Hypervisor](docs/hypervisor.md#redirects)). In the designer under *Domains*, in the API `/redirects`, in the
  text `[[redirect]]`. Needs the agent of this version on the host that answers.
- **A machine can leave for the internet through another host**, such as your gateway, and has its address there
  ([mail servers](docs/hypervisor.md#a-mail-server) need that): *Way to the internet* in the designer, `leaves_through` in the text and in the API. While that host is away nothing gets out, and never
  from home instead. Needs the agents of this version on both hosts.
- **Back to the designer after a logout:** `after_logout` in the configuration, `login.afterLogout` in the module ([Server](docs/server.md#with-kernoid)). The
  address has to be registered with the application, so nothing changes without it.
- **More at a command line:** `uflosc list`, `show`, `start`, `stop`, `remove`, `reach`, `since` and `history` ask a running management layer
  ([Server](docs/server.md#at-a-command-line)). `uflosc commands` describes them for other interfaces, as `api/commands.json`.
- **What others see of your names**, in the API ([DNS](docs/hypervisor.md#what-others-see)): how a zone is entered where the domain above it is managed,
  with its entry for DNSSEC (`delegation`), and for every web address where it leads and which certificate it has, who made it and until when it
  is good (`ways`). `POST /zones/<name>/check` and `POST /ways/<name>/check` look at once. The management layer now asks the resolver of its
  computer and the name servers of the domains above for the names in the plan, every hour. The certificates need the agents of this version.
- **Nobody overwrites what they have not seen**, if they ask for it: the cloud in the API has a version of every network, machine, rule, record,
  transfer, zone from elsewhere and host (`revisions`); with `If-Match` a change of an older one is refused with 412 ([API](docs/api.md#two-at-once)).
- **The history says names**: of the people who made a change, and of what is gone since. It can be read further back (`before`, `limit`). What people are
  called is in `people.json` beside the journal, for those who changed something: it can be deleted there, the journal keeps the id only.
- **Hosts say how much room they have**: processors, memory, and what is free on the disk. Needs the agents of this version.
- **What happened by itself**, in the API ([`/events`](docs/api.md#events)): hosts and machines that come and go, and what goes wrong.
- **Where access is decided**, in the API (`/access`), for administrators.
- **Who is signed in**, in the API: `me` in the cloud has their address, the id of their account and the page where they look after it, and `version` says
  which uflosc answers. In Rust, `Actor` has a new field, `email`.
- **Errors of the API say which field they are about**: `field`, such as `name` or `ways.0.name`, where it is one. In Rust, `AppError` has a new
  case for it, `Field`.
- **A terminal in the designer**, at the bottom (Alt+Shift+4): the commands of `uflosc` in the browser, with the same answers
  ([Server](docs/server.md#at-a-command-line)). It completes commands, names, services and options, says what was probably meant after a slip, and finds
  what was typed before; names in the answers lead to what they name. What was typed stays in the browser, without what looks like a secret.
- **Bars around the plan, each to be hidden:** on the left the pages *Overview*, *Machines*, *Networks and rules*, *Hosts* and *Domains*, and the whole cloud as a tree;
  on the right the properties of what is selected; at the bottom what needs you, what happened by itself and what changed since a text was applied. Three signs at the top show
  and hide them, as do Alt+Shift+1, 2 and 3; their edges can be dragged, and the browser remembers it. On a narrow screen one at a time lies over the plan.
- **Domains have a page of their own:** zones and web addresses, with whether their DNS leads here, which certificate they have and whether DNSSEC
  protects them, and for each what to enter elsewhere, to copy. A zone has its records, its name servers and who may fetch it there; the secret of a
  key is shown once. Zones and their records are no longer at the host.
- **Find or do something:** Ctrl+K, or Cmd+K on a Mac, leads to any machine, network, rule, host or page, and adds new ones.
- **The plan as lists, beside the designer:** *Designer* and *List* at the top switch between them. Machines, networks, rules and hosts each have a list
  to search and sort, machines also by host; what is selected and its form are the same in both. The browser remembers the choice.
- **A page with who changed what and when**, *History*: by day, to search, back to the first change. What is still there opens beside it.
- **A page for who gets in**, *Access*: one's own role, what the roles may do, and for administrators the way to where kernoid gives them.
- **The designer asks before something you typed is lost:** whoever selects something else, closes the panel or signs out with changes that are not
  saved chooses between saving, throwing away and going on. The browser asks the same when the page is closed.
- **The designer is light or dark as you choose**, or follows the system as before: three signs in the menu at the top right. The browser remembers the choice.
- **A menu for who is signed in,** at the top right behind their initials: the theme, settings, their account at kernoid, keyboard shortcuts, the
  documentation, licences, the version and *Sign out*.
  Without a login it stands for this computer. The settings say which page comes first and how the plan is shown, and put the bars back; they are
  kept in the browser.

### Changed

- On kernoid 0.14.1. For uflosc nothing else changes with it: logins, the journal and the keys stay as they are.
- **Lines in the designer lead around the boxes** instead of through them, and what a rule lets in is written where there is room.
- **The plan as a text, found machines and the latest changes** are on the page *Overview*, no longer in the panel when nothing is selected.
- **The form of a machine** is less than half as long: name, host, what it is made from, size and networks first; web addresses, ports, SSH keys and the system
  folded up, with what is in them. Who gets in and the agent have a side of their own, and *Start* and *Stop* are at the top. What is wrong stands at
  the field. A host sets the architecture of a machine that is placed on it, and of several networks any can be made the way out.
- **The forms of hosts, networks and rules** are made like that of a machine: what is rarely needed is folded up, what is wrong stands at the field,
  and what somebody else changed in the meantime is not overwritten. The rules and machines of a network and the agent of a host have a side of
  their own; the agent also says how large its host is.
- **The buttons of a form stay in sight** at the bottom of the panel, with whether there is something to save, and *Undo*. What somebody else changes
  shows in an open form as long as nothing is typed in it. On a narrow screen a form takes the whole height.
- **The edges of fields** are easier to see, on light and dark ground.
- **The text on the filled buttons** of the designer, such as *Sign in*, is easier to read on a light ground.

### Fixed

- **With a login, no update of a hypervisor was kept:** it asked the management layer without one, was refused and went back. Now
  the agent there notes when it was answered. 0.3.0 still asks the old way, so the first update goes in
  [two steps](docs/hypervisor.md#updating-it).
- **Signing out of the designer** now signs out of the login as well: until then the next one at that computer was let in without a password. Signing in
  leads back to the page one wanted, and who has no role yet can sign out.
- **A machine called `id` never started**, because QEMU took its name for an option. One called `ignore` got no address in its networks,
  and `infinite` or `3d` was taken for how long the address is good. Needs the agent of this version on its host.
- **Why a machine does not start** is what QEMU said, such as *QEMU: failed to initialize kvm: Permission denied*. Until now it said that a job of
  systemd had failed. Needs the agent of this version on its host.
  In the journal of the host, what a machine writes on its serial line is now from `uflosc-console`; from `uflosc-host` is only what QEMU and the
  agent's program say: `journalctl -u 'uflosc-vm@*' -t uflosc-console`.
- **A few strangers with a wrong key kept everybody out** of a machine whose SSH is at a port of a host: to the machine all of them have the
  address of that host, and sshd shuts out an address after a few failures. Images built with `uflosc.lib.guest` from now on do not, while they
  take keys only. Machines that are there need an update, and systems of your own [a line](docs/hypervisor.md#ports-from-outside).

## [0.3.0] – 2027-01-01

**Upgrading from 0.2.0:** back up the folder of the cloud, `cloud.key` in it above all, then update the hosts that take connections from
outside first, the management layer after them. The cloud and its agents stay as they are; invites nobody has taken yet end, as with every
restart. Nothing changes at the ports there are.

- **Look at the names in `uflosc.hypervisor.images`:** one with fewer than three parts, such as `web`, is now refused when the system is
  built. No machine was ever made from it, so give it a longer one, such as `you.nixos.web`.
- **Before you go back to 0.2.0, switch *Tell the machine who connects* off everywhere**, and the programs in the machines first. 0.2.0 opens the
  journal, but does not know the switch: the host then says nothing, and a program that waits for it answers nobody. It refuses a text
  of the cloud with `proxy = true` in it.
- **In Rust,** `Port` in `uflosc-core` and `uflosc-protocol` and `DescribedPort` in `uflosc-core` have a new field, `proxy`. Whoever makes one
  writes `proxy: false`.

### Added

- **The system in an image, for updates:** what `uflosc.lib.guest` returns has it as `nixos`, for `nixosConfigurations` and
  `nixos-rebuild` ([Machines](docs/hypervisor.md#machines)). The image itself is the same as before.
- **A port from outside can tell its machine who connects**, with the PROXY protocol, which a mail server needs
  ([Ports from outside](docs/hypervisor.md#ports-from-outside)). Off unless you switch it on at the port. Update the host first: one from
  before says nothing.

### Changed

- **A hypervisor is not built with an image no machine could be made from:** a name in `uflosc.hypervisor.images` needs at least three
  parts, such as `you.nixos.web`. Until now only making the machine failed.

### Fixed

- **`nix flake check --no-build` on a new machine**, also for flakes that build an image with `uflosc.lib.guest` or `nix/image.nix`: it ended
  with "path '/nix/store/…-source' is not valid", because nixpkgs was copied into the store once more. The images are the same as before.
- **`nix flake check --all-systems`** failed for `riscv64-linux`, where kernoid has no package for two of the tests.

## [0.2.0] – 2026-12-31

**Upgrading from 0.1.0:** back up the folder of the cloud, `cloud.key` in it above all, then update the management layer, the hosts and
the gateways, in any order. The cloud and its agents stay as they are; invites nobody has taken yet end, as with every restart. What is new
below works once the management layer and the hosts it concerns are of this version; until then everything goes on as before.

- **The way back ends with the first use of what is new.** 0.1.0 does not open a journal with a record of DNS in it, not even one taken
  out again. One with a port from outside, an address of IPv6 or a second host for a zone it opens, but does not know of them, and
  loses them at the next change of that machine or host. So the way back is the backup.
- **Zones are signed from now on**, by themselves. Nothing has to be entered for that, and nobody checks it before you enter the `DS` above
  ([Signatures](docs/hypervisor.md#signatures-dnssec)).
- **In a zone, `ns`, `ns2`, `ns3` and `ns4` are kept for name servers.** A machine with such a web address runs on, but cannot be changed,
  started or stopped before it has another one.
- **A text of the cloud kept in Git says nothing of ports yet.** Once there are some, take them into it (`uflosc describe`): `uflosc apply`
  with the older text takes them back, and `uflosc preview` says so.

### Added

- **Records of DNS of your own** in the zones a host answers for: `A`, `AAAA`, `CNAME`, `MX`, `TXT`, `SRV`, `CAA`, `TLSA` and `NS`, under the host in
  the designer and as `/api/v1/records`, for administrators. So a domain that takes mail can live in a zone
  ([Records of your own](docs/hypervisor.md#records-of-your-own)), with the certificate of its server
  ([DANE](docs/hypervisor.md#mail-that-is-only-delivered-to-your-server-dane)). Update the host that answers first: one from before leaves them out.
- **More than one name server for a zone**, up to four: write the zone at another host too. So its names are found while one host is down,
  and a zone moves to another host with everything in it ([A second name server](docs/hypervisor.md#a-second-name-server)).
- **IPv6 for web addresses and name servers**: a host can have an address of IPv6 beside its endpoint. The names that lead to it say so
  ([DNS](docs/hypervisor.md#dns)).
- **Ports from outside**: a port of a host everybody reaches can lead to a machine, over TCP, for what is not a web page, such as Git over
  SSH. In the designer at the machine, and as `[[vm.<name>.port]]` in the text ([Ports from outside](docs/hypervisor.md#ports-from-outside)).
  Update the host first: one from before does not listen.
- **DNSSEC**: every zone is signed by the management layer. The designer shows the entry that makes others check it, once all name servers of
  the zone answer with signatures ([Signatures](docs/hypervisor.md#signatures-dnssec)).

### Changed

- On kernoid 0.13.2. For uflosc nothing else changes with it: logins, the journal and the keys stay as they are.

## [0.1.0] – 2026-12-28

The first release. What there is so far, and how far it is tried, is in the [README](README.md) and at
[uflosc.dev](https://uflosc.dev); what is still open is marked **OPEN** there.

### Added

- **The management layer** `uflosc serve`: a cloud as a journal of signed events in one folder, the designer in the browser, the
  API, and a login with [kernoid](https://kernoid.org) in three roles. `describe`, `preview` and `apply` keep a cloud as a text.
- **The agents** `uflosc-host` on a host and `uflosc-agent` in a machine, and NixOS modules and images for hypervisors.
- **The licences of what others made** and is in the programs: the command `licenses` of `uflosc`, `uflosc-agent` and
  `uflosc-host`, `/licenses.txt` for the designer, and `/usr/share/doc` in the image.
- The management layer as a container image, `ghcr.io/uflosc/uflosc`, for x86-64 and ARM64, with `deploy/compose.yaml`
  ([In a container](docs/server.md#in-a-container)).
- The crates are made for crates.io, from the first release on: `cargo install --locked uflosc` builds the management layer,
  the designer in it. They name their dependencies with open ranges.

### Changed

For those who ran uflosc from its source before.

- On kernoid 0.12. Clouds, their journals and keys stay as they are. **A login's answer has to come from the provider asked**
  (RFC 9207): one that names another provider, has a parameter twice, or names none although the provider announces it, is
  refused ([With kernoid](docs/server.md#with-kernoid)).
- An address below `/assets/` that is not there answers 404 instead of the designer's page.
- The command lines are read by kernoid's own parser instead of clap: commands, options, defaults, variables and exit codes
  stay. Different are the wording of errors and help – the commands for units are listed now, too –, and an environment
  variable that is set but empty counts as not set. `uflosc-agent` with options but no command ends with 2, as without any.
- What `uflosc serve` logs has the time in front of each line.
- The text of the documentation is under CC BY 4.0, the description of the API (`api/openapi.json`) under MIT; the
  software stays AGPL-3.0-or-later.

### Removed

- The packages rust-embed, tracing-core and openapi-fetch: `kernoid-embed`, `kernoid-runtime` and `@kernoid/sdk` do what they did.
- The packages anyhow, clap, reqwest, tracing-subscriber and `@tsconfig/svelte`: kernoid's crates and a few lines of our own
  do what they did. `dependencies.toml` says why each package that is left is there.
