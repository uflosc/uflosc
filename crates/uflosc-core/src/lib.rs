// SPDX-License-Identifier: AGPL-3.0-or-later
//! The domain of uflosc, without I/O: a cloud is a description – networks, virtual machines, the hosts they run on and
//! the guests whose agents have joined – and a list of [`Change`]s that made it. Every interface changes the same
//! description; what runs is brought to it.
//!
//! A change is checked against the state before it is written ([`Cloud::check`]) and then applied ([`Cloud::apply`]).
//! Applying never fails: a journal is read again with the rules of a later version, and journals of several devices
//! may meet one day.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use misfit::{At, misfit};

mod announcements;
mod changing;
mod cidr;
mod copies;
mod description;
mod dynamic;
mod misfit;
mod outside;
mod plan;
mod preview;
mod records;
mod redirects;
mod rules;
mod transfers;
mod vpn;

pub use announcements::{Announcement, Provider};
pub use changing::Changing;
pub use cidr::Cidr;
pub use copies::Copied;
pub use description::{
    DescribedAddress, DescribedInterface, DescribedNetwork, DescribedPort, DescribedRedirect, DescribedRule,
    DescribedVm, Description, FORMAT,
};
pub use dynamic::{Dynamic, Updates};
pub use misfit::Misfit;
pub use outside::{INSIDE, Outside, on_the_internet, on_the_internet_v6};
pub use plan::Problems;
pub use preview::{Apart, Difference, Field, Happens, Picture, Preview, Reach};
pub use records::{CaaTag, NAME_SERVERS_MAX, RECORDS_MAX, Record, RecordData, TEXT_MAX};
pub use redirects::{REDIRECT_NAMES_MAX, REDIRECTS_MAX, Redirect, TARGET_MAX};
pub use rules::{NOTE_MAX, Probe, RULES_MAX, Rule, SERVICES_MAX, Service, Side, Why, shared};
pub use transfers::{Transfer, TsigAlgorithm, TsigKey, key_name};
pub use vpn::{DEVICE_NAME_MAX, DEVICES, DEVICES_MAX, Device, VPN_DESIGNER, VPN_NAMES, Vpn, challenge, device_range};

/// The longest name: a label of DNS, because machines and networks are reached by it.
pub const NAME_MAX: usize = 63;

/// Why something is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// A name that is not a label of DNS.
    #[error("{0:?} is not a name: 1 to {NAME_MAX} of a-z, 0-9 and -, starting with a letter and not ending with -")]
    Name(String),
    /// A name something of the same kind has.
    #[error("the name {0:?} is taken")]
    NameTaken(String),
    /// Text that is not an IPv4 network.
    #[error("{0:?} is not a private IPv4 network from /16 to /29, such as 10.10.0.0/24")]
    Cidr(String),
    /// Two networks with addresses in common.
    #[error("the addresses overlap those of the network {0:?}")]
    Overlap(String),
    /// No address left.
    #[error("the network {0:?} has no free address")]
    Full(String),
    /// An address outside its network, reserved, or in use.
    #[error("the address {0} cannot be used in the network {1:?}")]
    Address(std::net::Ipv4Addr, String),
    /// Something that is still used.
    #[error("{0:?} is still used by {1}")]
    InUse(String, String),
    /// A size out of range.
    #[error("{0}")]
    Size(&'static str),
    /// macOS on something that is not Apple silicon.
    #[error("macOS runs on Apple silicon only: aarch64, on a host with macOS")]
    MacOs,
    /// A host that cannot run the machine.
    #[error("the host {0:?} cannot run it: another architecture or system")]
    Host(String),
    /// Something that is not the public key of a host's link.
    #[error("not a public key of WireGuard – `uflosc-host key` shows it on the host")]
    LinkKey,
    /// Something that is not the public key of a device.
    #[error("not a public key of WireGuard: 32 bytes in base64")]
    DeviceKey,
    /// A way in for devices that cannot be.
    #[error("the way in for devices needs {0}")]
    Vpn(&'static str),
    /// Something that is not a place in a network others can reach.
    #[error("{0:?} is not a name or address with a port, such as 203.0.113.7:51820")]
    Endpoint(String),
    /// Something that is not an address of IPv6 others reach.
    #[error("{0:?} is not an address of IPv6 on the internet, such as 2a01:db8::7")]
    Ipv6(String),
    /// Something that is not a name of the internet.
    #[error("{0:?} is not a domain name in lower case, such as www.example.org")]
    Domain(String),
    /// A way from outside that leads nowhere.
    #[error("the way {0:?} needs {1}")]
    Way(String, &'static str),
    /// A redirect that cannot be.
    #[error("the redirect {0:?} needs {1}")]
    Redirect(String, &'static str),
    /// A redirect that leads back to itself, over others or at once.
    #[error("it would lead in a circle: {0}")]
    Circle(String),
    /// A port of a host that leads nowhere.
    #[error("port {0} from outside needs {1}")]
    Port(u16, &'static str),
    /// A way out that leads nowhere.
    #[error("to leave through another host, {0:?} needs {1}")]
    Leaves(String, &'static str),
    /// A rule that cannot be.
    #[error("the rule {0:?} needs {1}")]
    Rule(String, &'static str),
    /// Text that is not a service.
    #[error("{0:?} is not a service, such as tcp/5432, udp/53 or ping")]
    Service(String),
    /// A zone of DNS whose host cannot answer for it.
    #[error(
        "the host of the zone {0:?} needs an address of IPv4 it is reached at from everywhere, such as 203.0.113.7:51820"
    )]
    Zone(String),
    /// A name in a zone of DNS that is managed elsewhere.
    #[error("{0:?} is in the zone {1}, which is managed elsewhere, at {2}: enter it there")]
    Elsewhere(String, String, String),
    /// A record of DNS that cannot be.
    #[error("the {1} record of {0:?} needs {2}")]
    Record(String, &'static str, &'static str),
    /// Something that is not an SSH public key on one line.
    #[error("not an SSH public key on one line")]
    SshKey,
    /// Something that is not a recipe's name.
    #[error("{0:?} is not a recipe, such as omaflake.nixos.neovim-minimal")]
    Recipe(String),
    /// A machine that is to run, without what it takes.
    #[error("{0:?} cannot be started or stopped: it needs {1}")]
    Power(String, &'static str),
    /// Nothing with this id.
    #[error("there is no {0} {1}")]
    Missing(&'static str, String),
}

type Result<T> = std::result::Result<T, DomainError>;
/// What comes out of looking a change over.
type Checked = std::result::Result<(), Misfit>;

/// Checks a name: a label of DNS in lower case.
pub fn check_name(name: &str) -> Result<()> {
    let inner = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    let valid = (1..=NAME_MAX).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name.bytes().all(inner);
    if valid { Ok(()) } else { Err(DomainError::Name(name.to_owned())) }
}

/// A processor architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub enum Arch {
    /// AMD and Intel, 64 bits.
    #[serde(rename = "x86_64")]
    X86_64,
    /// ARM, 64 bits – Apple silicon among them.
    #[serde(rename = "aarch64")]
    Aarch64,
    /// RISC-V, 64 bits.
    #[serde(rename = "riscv64")]
    Riscv64,
}

impl Arch {
    /// The architecture this program was built for, if uflosc knows it.
    pub fn here() -> Option<Self> {
        match std::env::consts::ARCH {
            "x86_64" => Some(Arch::X86_64),
            "aarch64" => Some(Arch::Aarch64),
            "riscv64" => Some(Arch::Riscv64),
            _ => None,
        }
    }
}

/// The system of a virtual machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum System {
    /// NixOS.
    Nixos,
    /// macOS, on Apple silicon only.
    Macos,
}

/// A private network of the cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Network {
    /// Unique in the cloud.
    pub id: String,
    /// A label of DNS.
    pub name: String,
    /// Its addresses.
    #[cfg_attr(feature = "schema", schema(value_type = String, example = "10.10.0.0/24"))]
    pub cidr: Cidr,
    /// Whether its machines reach each other only where a rule allows it; otherwise all in it reach all.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub closed: bool,
    /// What its machines on hypervisors reach outside the cloud, on the way through it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub outside: Outside,
}

/// A machine's place in a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Interface {
    /// The network's id.
    pub network: String,
    /// Its address there.
    #[cfg_attr(feature = "schema", schema(value_type = String, example = "10.10.0.2"))]
    pub address: std::net::Ipv4Addr,
}

/// A way from outside to a machine: a web address. A host everybody reaches takes the requests, with a certificate for the
/// name, and passes them on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Way {
    /// The domain name. Its entry in DNS has to lead to that host.
    #[cfg_attr(feature = "schema", schema(example = "www.example.org"))]
    pub name: String,
    /// The port the machine listens at, for HTTP.
    pub port: u16,
    /// The host that takes the requests: one with an endpoint.
    pub host: String,
}

/// A port of a host everybody reaches that leads to a machine, for TCP: Git over SSH, say. The host passes on what comes, and
/// does not look into it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Port {
    /// The host that takes the connections: one with an endpoint.
    pub host: String,
    /// The port there.
    #[cfg_attr(feature = "schema", schema(example = 2222))]
    pub outside: u16,
    /// The port the machine listens at.
    #[cfg_attr(feature = "schema", schema(example = 22))]
    pub inside: u16,
    /// Whether the host says first who connects, with the PROXY protocol. The machine has to expect that, or it understands
    /// nobody.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proxy: bool,
}

/// The ports a host needs itself: DNS, web addresses, and the management layer. Those of its administrator, such as the one
/// for SSH, only the host knows.
const TAKEN: [u16; 5] = [53, 80, 443, 18110, 18111];

/// What somebody asked for last: the machine on or off. Its host does it once. When the machine is switched on or off
/// elsewhere later, that is shown and not undone; asking again is a new wish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Power {
    /// On or off.
    pub on: bool,
    /// When, in milliseconds since 1970; every wish is later than the one before.
    pub asked: u64,
}

/// A virtual machine as it should be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Vm {
    /// Unique in the cloud.
    pub id: String,
    /// A label of DNS: how the other machines reach it.
    pub name: String,
    /// What runs in it.
    pub system: System,
    /// The architecture it needs.
    pub arch: Arch,
    /// Processors, 1 to 256.
    pub cpus: u32,
    /// Memory in MiB, from 512.
    pub memory_mib: u64,
    /// Disk in GiB, from 1.
    pub disk_gib: u64,
    /// The host it is meant for; none: not placed yet.
    #[serde(default)]
    pub host: Option<String>,
    /// Its networks.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub interfaces: Vec<Interface>,
    /// SSH public keys its agent lets in.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub ssh_keys: Vec<String>,
    /// The web addresses it is reached at from outside.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub ways: Vec<Way>,
    /// The ports of hosts that lead to it from outside.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub ports: Vec<Port>,
    /// The host it leaves for the internet through, by id, and whose address others see then: a mail server needs one that
    /// stays. None: the host it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves_through: Option<String>,
    /// The recipe its host makes it from, as omaflake names it; none: uflosc does not make it.
    #[serde(default)]
    pub recipe: Option<String>,
    /// Whether it was asked to run; none: never yet, and nothing was made.
    #[serde(default)]
    pub power: Option<Power>,
}

impl Vm {
    /// Whether both are made of the same and in the same place: what cannot change once a machine is there.
    pub fn made_like(&self, other: &Vm) -> bool {
        let made_of = |vm: &Vm| (vm.host.clone(), vm.system, vm.arch, vm.recipe.clone());
        made_of(self) == made_of(other)
    }
}

/// What makes a host run virtual machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Driver {
    /// omaflake on a computer that also does other things.
    Omaflake,
    /// uflosc itself as the hypervisor of the machine, with QEMU and KVM.
    Hypervisor,
    /// Nothing: the host is a gateway, which only connects the others.
    Gateway,
}

/// The system of a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum HostSystem {
    /// Linux with KVM.
    Linux,
    /// macOS.
    Macos,
}

/// The addresses hosts have for each other, inside their links.
pub const LINKS: &str = "10.201.0.0/16";

/// What the API calls the places of a machine in networks.
const NETWORKS: &str = "networks";

fn links() -> Cidr {
    LINKS.parse().expect("a network")
}

/// How the other hosts reach a host, with WireGuard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Link {
    /// Its address among the hosts, of [`LINKS`].
    #[cfg_attr(feature = "schema", schema(value_type = String, example = "10.201.0.2"))]
    pub address: std::net::Ipv4Addr,
    /// Its public key, once it is known. The other half never leaves the host.
    #[serde(default)]
    pub key: Option<String>,
    /// Where every other host reaches it, such as `203.0.113.7:51820`; none: it is behind something that lets nobody in,
    /// and goes to the others itself.
    #[serde(default)]
    pub endpoint: Option<String>,
}

/// What one host needs to know to reach others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer<'a> {
    /// The host it talks to.
    pub host: &'a Host,
    /// The hosts it reaches through that one: itself, and those only it can pass on to.
    pub reaches: Vec<&'a Host>,
}

/// A real machine that runs virtual ones, or a gateway between those.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Host {
    /// Unique in the cloud.
    pub id: String,
    /// A label of DNS.
    pub name: String,
    /// Its system.
    pub system: HostSystem,
    /// Its architecture.
    pub arch: Arch,
    /// What runs its virtual machines.
    pub driver: Driver,
    /// How the other hosts reach it; none: they do not (yet).
    #[serde(default)]
    pub link: Option<Link>,
    /// Its address of IPv6 on the internet, for web addresses and DNS. The hosts reach each other at the link's endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schema(value_type = Option<String>, example = "2a01:db8::7"))]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// The zones of DNS it answers for, such as `cloud.example.org`: the web addresses below them, and
    /// the [`Record`]s in them.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub zones: Vec<String>,
    /// What it is called as the name server of a zone, one to four labels in it: `ns1` and `ns2` in `example.org` are
    /// `ns1.example.org` and `ns2.example.org`. A zone that is not here has the usual name: `ns`, or `ns2`, `ns3`, `ns4` at
    /// the next hosts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "schema", schema(example = json!({ "example.org": ["ns1", "ns2"] })))]
    pub name_servers: BTreeMap<String, Vec<String>>,
    /// Its address changes by itself, as most at home do. Then the one here is where it is at first, and where it was found
    /// counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changing: Option<Changing>,
}

impl Host {
    /// The address of IPv4 every other host reaches it at.
    pub fn public(&self) -> Option<std::net::Ipv4Addr> {
        self.link.as_ref()?.endpoint.as_ref()?.rsplit_once(':')?.0.parse().ok()
    }

    /// The addresses it is reached at from the internet, of IPv4 and IPv6.
    pub fn addresses(&self) -> impl Iterator<Item = std::net::IpAddr> {
        let at = || self.link.as_ref()?.endpoint.as_ref()?.rsplit_once(":").map(|(at, _)| at);
        let endpoint = at().and_then(|at| at.strip_prefix('[')?.strip_suffix(']')?.parse().ok());
        self.public().map(Into::into).into_iter().chain(self.ipv6.or(endpoint).map(Into::into))
    }

    /// Whether every other host reaches it.
    pub fn open(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.endpoint.is_some())
    }

    /// Whether the host can run a machine of this system and architecture.
    pub fn runs(&self, system: System, arch: Arch) -> bool {
        self.driver != Driver::Gateway
            && self.arch == arch
            && (system != System::Macos || self.system == HostSystem::Macos)
    }
}

/// A running system whose agent has joined the cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Guest {
    /// Unique in the cloud.
    pub id: String,
    /// What it is called where it runs: the name omaflake gave the machine, or its host name.
    pub name: String,
    /// The verifying key of its agent, base64url.
    pub key: String,
    /// The virtual machine of the description it is.
    #[serde(default)]
    pub vm: Option<String>,
    /// The public key of its own link, with which it gets into the networks of its machine wherever that runs.
    #[serde(default)]
    pub link_key: Option<String>,
}

/// Where something is drawn in the designer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Place {
    /// From the left.
    pub x: i32,
    /// From the top.
    pub y: i32,
}

/// One change of the cloud – what the journal keeps. `*_set` carries the whole new value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// A network is new or changed.
    NetworkSet { network: Network },
    /// A network is gone.
    NetworkRemoved { id: String },
    /// A machine is new or changed.
    VmSet { vm: Vm },
    /// A machine is gone.
    VmRemoved { id: String },
    /// A rule is new or changed.
    RuleSet { rule: Rule },
    /// A rule is gone.
    RuleRemoved { id: String },
    /// A record of DNS is new or changed.
    RecordSet { record: Record },
    /// A record of DNS is gone.
    RecordRemoved { id: String },
    /// Somebody elsewhere may fetch a zone, or how that was changed.
    TransferSet { transfer: Transfer },
    /// Somebody may not fetch a zone any more.
    TransferRemoved { id: String },
    /// Hosts fetch a zone that is managed elsewhere, or how that was changed.
    CopySet { copy: Copied },
    /// A zone that is managed elsewhere is not fetched any more.
    CopyRemoved { id: String },
    /// A name whose address a device reports was added, or got another password.
    DynamicSet { dynamic: Dynamic },
    /// A device may not report an address any more, and its name has none.
    DynamicRemoved { id: String },
    /// Where devices report their addresses; none: nowhere.
    UpdatesSet { updates: Option<Updates> },
    /// A host tells a provider elsewhere where it is, or does it differently.
    AnnouncementSet { announcement: Announcement },
    /// It does not any more.
    AnnouncementRemoved { id: String },
    /// Names that lead to a web address are new or changed.
    RedirectSet { redirect: Redirect },
    /// Names do not lead there any more.
    RedirectRemoved { id: String },
    /// Where devices of people get in; none: nowhere.
    VpnSet { vpn: Option<Vpn> },
    /// A device may link itself, or how it is called was changed.
    DeviceSet { device: Device },
    /// A device may not link itself any more. The rules that name it go with it.
    DeviceRemoved { id: String },
    /// A host is new or changed.
    HostSet { host: Host },
    /// A host is gone.
    HostRemoved { id: String },
    /// A guest has joined, or belongs to another machine now.
    GuestSet { guest: Guest },
    /// A guest is not trusted any more.
    GuestRemoved { id: String },
    /// The agent of a host has joined; it replaces the one before.
    HostAgentSet { host: String, key: String },
    /// The agent of a host is not trusted any more.
    HostAgentRemoved { host: String },
    /// The management layer itself runs on this host.
    HomeSet { host: String },
    /// Something was moved in the designer.
    Moved { id: String, place: Place },
    /// Whether the consoles of machines can be opened, all or that of one machine. They can unless this says otherwise.
    ConsolesSet {
        /// The machine; none: all of the cloud.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vm: Option<String>,
        on: bool,
    },
    /// Somebody opened the console of a machine. What is typed and shown there is written down nowhere.
    ConsoleOpened { session: String, vm: String },
    /// The console is closed again.
    ConsoleClosed { session: String, vm: String, why: ConsoleEnd },
    /// Several changes of networks, machines, rules and redirects that count together or not at all. What takes something
    /// away comes first. A text that is applied is always written like this, with one change or even none: it says what the plan was
    /// then.
    Many { changes: Vec<Change> },
}

/// Why somebody's console of a machine was closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub enum ConsoleEnd {
    /// They closed it.
    Left,
    /// Their login has ended.
    LoggedOut,
    /// They do not have the role any more.
    NoRole,
    /// They typed nothing for a while.
    Idle,
    /// It was open for as long as one may be.
    Long,
    /// They did not take what the machine wrote.
    Slow,
    /// The consoles of the cloud were switched off.
    SwitchedOff,
    /// The machine went off or was removed.
    Off,
    /// The host of the machine does not answer, or could not open it.
    Host,
    /// The management layer was restarted.
    Restart,
}

impl ConsoleEnd {
    /// As the journal and the API write it.
    pub fn name(self) -> &'static str {
        match self {
            ConsoleEnd::Left => "left",
            ConsoleEnd::LoggedOut => "logged_out",
            ConsoleEnd::NoRole => "no_role",
            ConsoleEnd::Idle => "idle",
            ConsoleEnd::Long => "long",
            ConsoleEnd::Slow => "slow",
            ConsoleEnd::SwitchedOff => "switched_off",
            ConsoleEnd::Off => "off",
            ConsoleEnd::Host => "host",
            ConsoleEnd::Restart => "restart",
        }
    }
}

/// The cloud as its changes made it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cloud {
    /// The networks by id.
    pub networks: BTreeMap<String, Network>,
    /// The virtual machines by id.
    pub vms: BTreeMap<String, Vm>,
    /// The rules by id.
    pub rules: BTreeMap<String, Rule>,
    /// The records of DNS by id.
    pub records: BTreeMap<String, Record>,
    /// Who may fetch which zone, by id.
    pub transfers: BTreeMap<String, Transfer>,
    /// The zones that are managed elsewhere, by id.
    pub copies: BTreeMap<String, Copied>,
    /// The names whose address a device reports, by id.
    pub dynamics: BTreeMap<String, Dynamic>,
    /// Where they report.
    pub updates: Option<Updates>,
    /// The names at providers elsewhere that hosts tell their address for, by id.
    pub announcements: BTreeMap<String, Announcement>,
    /// The names that lead to a web address elsewhere, by id.
    pub redirects: BTreeMap<String, Redirect>,
    /// Where devices of people get in.
    pub vpn: Option<Vpn>,
    /// The devices that may, by id.
    pub devices: BTreeMap<String, Device>,
    /// The hosts by id.
    pub hosts: BTreeMap<String, Host>,
    /// Which host is which name server of a zone, from 1 on. A host keeps its number as long as it has the zone: the
    /// name with it is written down where the domain above is managed, unless others were chosen for it
    /// ([`Host::name_servers`]).
    pub name_servers: BTreeMap<String, BTreeMap<u8, String>>,
    /// The guests by id.
    pub guests: BTreeMap<String, Guest>,
    /// The verifying keys of the hosts' agents, base64url, by host.
    pub host_agents: BTreeMap<String, String>,
    /// The host the management layer runs on, if that is one.
    pub home: Option<String>,
    /// Where things are drawn, by id.
    pub places: BTreeMap<String, Place>,
    /// Whether nobody may open the consoles of machines.
    pub consoles_off: bool,
    /// The machines whose console nobody may open.
    pub no_console: BTreeSet<String>,
    /// The consoles that are open: the machine, by session.
    pub consoles: BTreeMap<String, String>,
}

fn unique<'a>(name: &str, id: &str, mut others: impl Iterator<Item = (&'a String, &'a String)>) -> Result<()> {
    check_name(name)?;
    match others.any(|(other, taken)| other != id && taken == name) {
        true => Err(DomainError::NameTaken(name.to_owned())),
        false => Ok(()),
    }
}

fn missing<T>(found: Option<T>, what: &'static str, id: &str) -> Result<T> {
    found.ok_or_else(|| DomainError::Missing(what, id.to_owned()))
}

/// Whether `text` is one line that looks like an SSH public key without options before it: options could run commands.
fn ssh_key(text: &str) -> bool {
    let known = |kind: &str| {
        matches!(kind, "ssh-ed25519" | "ssh-rsa" | "sk-ssh-ed25519@openssh.com" | "sk-ecdsa-sha2-nistp256@openssh.com")
            || matches!(kind, "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp521")
    };
    let mut parts = text.split(' ');
    let kind = parts.next().is_some_and(known);
    let data = |data: &str| {
        data.len() >= 32 && data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    };
    kind && parts.next().is_some_and(data) && text.len() <= 8192 && !text.chars().any(char::is_control)
}

/// Whether `text` is 32 bytes in base64, as WireGuard writes its keys.
fn link_key(text: &str) -> bool {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/');
    text.len() == 44 && text.ends_with('=') && text.bytes().take(43).all(known)
}

/// Whether `text` is an address of IPv4, one of IPv6 in brackets or a name, with a port.
fn endpoint(text: &str) -> bool {
    let Some((name, port)) = text.rsplit_once(':') else { return false };
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
    let v6 = name.strip_prefix('[').and_then(|name| name.strip_suffix(']'));
    let there = match v6 {
        Some(address) => address.parse::<std::net::Ipv6Addr>().is_ok(),
        None => (1..=253).contains(&name.len()) && !name.starts_with('-') && name.bytes().all(known),
    };
    there && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port > 0)
}

/// Whether `text` is a whole domain name in lower case, without a dot at its end.
fn domain(text: &str) -> bool {
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    let label = |label: &str| {
        (1..=NAME_MAX).contains(&label.len())
            && label.bytes().all(known)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let last = text.rsplit('.').next().unwrap_or_default();
    text.len() <= 253
        && text.contains('.')
        && text.split('.').all(label)
        && last.starts_with(|c: char| c.is_ascii_lowercase())
}

/// Whether a domain name is a zone or below it.
pub fn within(name: &str, zone: &str) -> bool {
    name.strip_suffix(zone).is_some_and(|before| before.is_empty() || before.ends_with('.'))
}

/// Whether `text` can be a recipe of omaflake: `<author>.<platform>.<name>`, with a version after an `@` or without.
fn recipe(text: &str) -> bool {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'@' | b':' | b'/');
    text.len() <= 200 && text.split('.').count() >= 3 && text.bytes().all(known)
}

impl Cloud {
    /// Whether a change fits the cloud as it is.
    pub fn check(&self, change: &Change) -> Result<()> {
        self.look_over(change).map_err(|misfit| misfit.error)
    }

    /// The same, and which part of the change does not fit.
    pub fn look_over(&self, change: &Change) -> Checked {
        match change {
            Change::NetworkSet { network } => self.check_network(network),
            Change::NetworkRemoved { id } => {
                let network = missing(self.networks.get(id), "network", id)?;
                let user = self.vms.values().find(|vm| vm.interfaces.iter().any(|i| i.network == *id));
                user.map_or(Ok(()), |vm| Err(DomainError::InUse(network.name.clone(), vm.name.clone())))?;
                Ok(self.check_unruled(&Side::Network { id: id.clone() })?)
            }
            Change::VmSet { vm } => self.check_vm(vm),
            Change::VmRemoved { id } => {
                missing(self.vms.get(id), "machine", id)?;
                Ok(self.check_unruled(&Side::Vm { id: id.clone() })?)
            }
            Change::RuleSet { rule } => self.check_rule(rule),
            Change::RuleRemoved { id } => Ok(missing(self.rules.get(id), "rule", id).map(drop)?),
            Change::RecordSet { .. } | Change::RecordRemoved { .. } => self.check_record_change(change),
            Change::TransferSet { .. } | Change::TransferRemoved { .. } => self.check_transfer_change(change),
            Change::RedirectSet { .. } | Change::RedirectRemoved { .. } => self.check_redirect_change(change),
            Change::CopySet { .. } | Change::CopyRemoved { .. } => self.check_copy_change(change),
            Change::DynamicSet { .. } | Change::DynamicRemoved { .. } | Change::UpdatesSet { .. } => {
                self.check_dynamic_change(change)
            }
            Change::AnnouncementSet { .. } | Change::AnnouncementRemoved { .. } => {
                self.check_announcement_change(change)
            }
            Change::VpnSet { .. } | Change::DeviceSet { .. } | Change::DeviceRemoved { .. } => {
                self.check_vpn_change(change)
            }
            Change::HostSet { host } => {
                unique(&host.name, &host.id, self.hosts.iter().map(|(id, h)| (id, &h.name))).at("name")?;
                self.check_link(host)?;
                self.check_zones(host)?;
                self.check_recorded(&host.id, Some(host)).at("zones")?;
                self.check_servers(host)?;
                self.check_copies(&host.id, Some(host))?;
                self.check_reported(host)?;
                self.check_entered(&host.id, Some(host))?;
                self.check_announced(&host.id, Some(host))?;
                if host.system == HostSystem::Macos && host.arch != Arch::Aarch64 {
                    return misfit("arch", DomainError::MacOs);
                }
                if !host.open()
                    && let Some(user) = self.led_through(&host.id)
                {
                    return misfit("endpoint", DomainError::InUse("the address everybody reaches it at".into(), user));
                }
                let mut placed = self.vms.values().filter(|vm| vm.host.as_ref() == Some(&host.id));
                match placed.all(|vm| host.runs(vm.system, vm.arch)) {
                    true => Ok(()),
                    false => Err(DomainError::Host(host.name.clone()).into()),
                }
            }
            Change::HostRemoved { id } => {
                let host = missing(self.hosts.get(id), "host", id)?;
                let user = self.vms.values().find(|vm| vm.host.as_ref() == Some(id)).map(|vm| vm.name.clone());
                let user = user.or_else(|| self.led_through(id));
                user.map_or(Ok(()), |user| Err(DomainError::InUse(host.name.clone(), user)))?;
                self.check_copies(id, None)?;
                self.check_announced(id, None)?;
                self.check_entered(id, None)?;
                Ok(self.check_recorded(id, None)?)
            }
            Change::GuestSet { guest } => {
                if let Some(key) = &guest.link_key {
                    // A copied machine has the key of the first one: two with one key would take turns.
                    if !link_key(key) {
                        return Err(DomainError::LinkKey.into());
                    } else if self.linked_with(key, &guest.id).is_some() {
                        return Err(DomainError::InUse("the key of its link".into(), "another one".into()).into());
                    }
                }
                let vm = guest.vm.as_ref().map(|id| missing(self.vms.get(id), "machine", id)).transpose().at("vm")?;
                let other = |g: &&Guest| g.id != guest.id && g.vm.is_some() && g.vm == guest.vm;
                match (vm, self.guests.values().find(other)) {
                    (Some(vm), Some(other)) => misfit("vm", DomainError::InUse(vm.name.clone(), other.name.clone())),
                    _ => Ok(()),
                }
            }
            Change::GuestRemoved { id } => Ok(missing(self.guests.get(id), "guest", id).map(drop)?),
            Change::HostAgentSet { host, key } => {
                missing(self.hosts.get(host), "host", host)?;
                match self.host_agents.iter().find(|(id, taken)| *id != host && *taken == key) {
                    Some((other, _)) => Err(DomainError::InUse("the agent".into(), other.clone()).into()),
                    None => Ok(()),
                }
            }
            Change::HomeSet { host } => missing(self.hosts.get(host), "host", host).map(drop).at("host"),
            Change::HostAgentRemoved { host } => Ok(missing(self.host_agents.get(host), "agent of", host).map(drop)?),
            Change::Many { changes } => Ok(self.check_many(changes)?),
            Change::ConsolesSet { vm: None, .. } => Ok(()),
            Change::ConsolesSet { vm: Some(vm), .. } => Ok(missing(self.vms.get(vm), "machine", vm).map(drop)?),
            Change::ConsoleOpened { vm, .. } => Ok(missing(self.vms.get(vm), "machine", vm).map(drop)?),
            Change::ConsoleClosed { session, .. } => {
                Ok(missing(self.consoles.get(session), "console", session).map(drop)?)
            }
            Change::Moved { id, .. } => {
                let known = self.networks.contains_key(id) || self.vms.contains_key(id) || self.hosts.contains_key(id);
                Ok(missing(known.then_some(()), "thing", id)?)
            }
        }
    }

    /// Several changes at once: what they lead to is checked, not every step there.
    fn check_many(&self, changes: &[Change]) -> Result<()> {
        let mut end = self.clone();
        for change in changes {
            match change {
                Change::NetworkRemoved { id } => missing(self.networks.get(id), "network", id).map(drop)?,
                Change::VmRemoved { id } => missing(self.vms.get(id), "machine", id).map(drop)?,
                Change::RuleRemoved { id } => missing(self.rules.get(id), "rule", id).map(drop)?,
                Change::RedirectRemoved { id } => missing(self.redirects.get(id), "redirect", id).map(drop)?,
                Change::NetworkSet { .. } | Change::VmSet { .. } => {}
                Change::RuleSet { .. } | Change::RedirectSet { .. } => {}
                _ => return Err(DomainError::Size("only networks, machines, rules and redirects change together")),
            }
            end.apply(change.clone());
        }
        let gone = |rule: &&Rule| {
            let removed = |change: &Change| matches!(change, Change::RuleRemoved { id } if *id == rule.id);
            !end.rules.contains_key(&rule.id) && !changes.iter().any(removed)
        };
        if let Some(rule) = self.rules.values().find(gone) {
            // It would go with what it names, without a word.
            return Err(DomainError::InUse("what is removed".into(), format!("the rule {:?}", self.rule_name(rule))));
        }
        let left = |vm: &&Vm| vm.interfaces.iter().any(|at| !end.networks.contains_key(&at.network));
        if let Some(vm) = end.vms.values().find(left) {
            return Err(DomainError::InUse("a network that is removed".into(), vm.name.clone()));
        }
        if end.rules.len() > RULES_MAX {
            return Err(DomainError::Size("a cloud has at most 512 rules"));
        }
        if end.redirects.len() > REDIRECTS_MAX {
            return Err(DomainError::Size("a cloud has at most 256 redirects"));
        }
        use Change::{NetworkRemoved, RedirectRemoved, RuleRemoved, VmRemoved};
        let gone = |change: &&Change| {
            matches!(change, NetworkRemoved { .. } | VmRemoved { .. } | RuleRemoved { .. } | RedirectRemoved { .. })
        };
        changes.iter().filter(|change| !gone(change)).try_for_each(|change| end.check(change))
    }

    /// What leads through this host: a web address, or a machine with a port there or that leaves through it.
    fn led_through(&self, host: &str) -> Option<String> {
        let way = self.web_names().find(|(_, at)| *at == host).map(|(name, _)| name.clone());
        let led =
            |vm: &&Vm| vm.ports.iter().any(|port| port.host == host) || vm.leaves_through.as_deref() == Some(host);
        let vpn = || self.vpn.as_ref().filter(|vpn| vpn.host == host).map(|vpn| vpn.name.clone());
        way.or_else(vpn).or_else(|| self.vms.values().find(led).map(|vm| vm.name.clone()))
    }

    fn check_zones(&self, host: &Host) -> Checked {
        if host.zones.len() > 64 {
            return misfit("zones", DomainError::Size("a host answers for at most 64 zones"));
        }
        let others = self.hosts.values().filter(|other| other.id != host.id);
        let taken: Vec<(&Host, &String)> =
            others.flat_map(|other| other.zones.iter().map(move |z| (other, z))).collect();
        for (at, zone) in host.zones.iter().enumerate() {
            let wrong = |error| misfit(format!("zones.{at}"), error);
            if !domain(zone) {
                return wrong(DomainError::Domain(zone.clone()));
            }
            if host.public().is_none() {
                return misfit("endpoint", DomainError::Zone(zone.clone()));
            }
            // One inside another would need to be handed on from there. The same one on several hosts: all answer for it.
            let meets = |other: &&String| within(zone, other) || within(other, zone);
            let elsewhere = taken.iter().map(|(_, other)| *other).filter(|other| *other != zone);
            if let Some(other) = elsewhere.chain(&host.zones[..at]).find(meets) {
                return wrong(DomainError::NameTaken(other.clone()));
            }
            let along = || taken.iter().filter(|(_, other)| *other == zone).map(|(other, _)| *other);
            if along().count() >= records::NAME_SERVERS_MAX {
                return wrong(DomainError::Size("at most 4 hosts answer for a zone"));
            }
            // Port 53 of one address leads to one of them only.
            if let Some(other) = along().find(|other| other.public() == host.public()) {
                return misfit("endpoint", DomainError::InUse("the address it answers at".into(), other.name.clone()));
            }
        }
        Ok(())
    }

    fn check_ways(&self, vm: &Vm) -> Checked {
        if vm.ways.len() > 64 {
            return misfit("ways", DomainError::Size("a machine has at most 64 ways from outside"));
        }
        for (at, way) in vm.ways.iter().enumerate() {
            if !domain(&way.name) {
                return misfit(format!("ways.{at}.name"), DomainError::Domain(way.name.clone()));
            }
            let others = self.vms.values().filter(|other| other.id != vm.id).flat_map(|other| &other.ways);
            if others.chain(&vm.ways[..at]).any(|other| other.name == way.name) {
                return misfit(format!("ways.{at}.name"), DomainError::NameTaken(way.name.clone()));
            }
            if let Some(by) = self.redirected(&way.name) {
                return misfit(format!("ways.{at}.name"), DomainError::InUse(way.name.clone(), by));
            }
            let needs = |field: &str, what| {
                let field = if field == NETWORKS { field.to_owned() } else { format!("ways.{at}.{field}") };
                misfit(field, DomainError::Way(way.name.clone(), what))
            };
            if way.port == 0 {
                return needs("port", "a port from 1 to 65535");
            }
            if !missing(self.hosts.get(&way.host), "host", &way.host).at(&format!("ways.{at}.host"))?.open() {
                return needs("host", "a host that is reached from everywhere, such as a gateway");
            }
            if vm.interfaces.is_empty() {
                return needs(NETWORKS, "its machine to be in a network");
            }
        }
        self.check_ways_recorded(vm)
    }

    fn check_ports(&self, vm: &Vm) -> Checked {
        if vm.ports.len() > 64 {
            return misfit("ports", DomainError::Size("a machine has at most 64 ports of hosts"));
        }
        let others = || self.vms.values().filter(|other| other.id != vm.id);
        for (at, port) in vm.ports.iter().enumerate() {
            let needs = |field: &str, what| {
                let field = if field == NETWORKS { field.to_owned() } else { format!("ports.{at}.{field}") };
                misfit(field, DomainError::Port(port.outside, what))
            };
            if port.outside == 0 || port.inside == 0 {
                return needs(if port.outside == 0 { "outside" } else { "inside" }, "ports from 1 to 65535");
            }
            if TAKEN.contains(&port.outside) {
                return needs("outside", "another number: hosts need this one themselves");
            }
            let host = missing(self.hosts.get(&port.host), "host", &port.host).at(&format!("ports.{at}.host"))?;
            if !host.open() {
                return needs("host", "a host that is reached from everywhere, such as a gateway");
            }
            if vm.interfaces.is_empty() {
                return needs(NETWORKS, "its machine to be in a network");
            }
            let same = |other: &Port| (&other.host, other.outside) == (&port.host, port.outside);
            let user = others().find(|other| other.ports.iter().any(same));
            if let Some(user) = user.or_else(|| vm.ports[..at].iter().any(same).then_some(vm)) {
                let taken = format!("port {} of {}", port.outside, host.name);
                return misfit(format!("ports.{at}.outside"), DomainError::InUse(taken, user.name.clone()));
            }
        }
        Ok(())
    }

    fn check_leaves(&self, vm: &Vm) -> Checked {
        let Some(id) = &vm.leaves_through else { return Ok(()) };
        let needs = |field: &str, what| misfit(field, DomainError::Leaves(vm.name.clone(), what));
        let host = missing(self.hosts.get(id), "host", id).at("leaves_through")?;
        if !host.open() {
            return needs("leaves_through", "a host that is reached from everywhere, such as a gateway");
        }
        if vm.interfaces.is_empty() {
            return needs(NETWORKS, "to be in a network");
        }
        let Some(on) = &vm.host else { return Ok(()) };
        if on == id {
            return needs("leaves_through", "another one than it is on: that is where it leaves anyway");
        }
        if self.hosts.get(on).is_some_and(|on| on.driver == Driver::Omaflake) {
            return needs("host", "to be on a hypervisor: in omaflake it leaves through the computer it runs on");
        }
        // WireGuard takes what comes from everywhere from one peer only.
        let mut beside = self.vms.values().filter(|other| other.id != vm.id && other.host.as_ref() == Some(on));
        match beside.any(|other| other.leaves_through.as_ref().is_some_and(|other| other != id)) {
            true => needs("leaves_through", "the same one as the other machines on its host that do"),
            false => Ok(()),
        }
    }

    fn check_link(&self, host: &Host) -> Checked {
        if let Some(address) = &host.ipv6 {
            // What is given out: 2000::/3.
            if address.segments()[0] >> 13 != 1 {
                return misfit("ipv6", DomainError::Ipv6(address.to_string()));
            }
            if !host.open() {
                return misfit("endpoint", DomainError::Endpoint(String::new()));
            }
            if let Some(other) = self.hosts.values().find(|other| other.id != host.id && other.ipv6 == host.ipv6) {
                return misfit("ipv6", DomainError::InUse(address.to_string(), other.name.clone()));
            }
        }
        self.check_changing(host)?;
        let Some(link) = &host.link else { return Ok(()) };
        if link.key.as_ref().is_some_and(|key| !link_key(key)) {
            return misfit("link_key", DomainError::LinkKey);
        }
        if let Some(text) = link.endpoint.as_ref().filter(|text| !endpoint(text)) {
            return misfit("endpoint", DomainError::Endpoint(text.clone()));
        }
        if !links().usable(link.address) {
            return Err(DomainError::Address(link.address, LINKS.into()).into());
        }
        for other in self.hosts.values().filter(|other| other.id != host.id) {
            let Some(taken) = &other.link else { continue };
            if taken.address == link.address {
                return Err(DomainError::Address(link.address, LINKS.into()).into());
            }
        }
        if let Some(other) = link.key.as_ref().and_then(|key| self.linked_with(key, &host.id)) {
            return misfit("link_key", DomainError::InUse("the key".into(), other));
        }
        Ok(())
    }

    /// The first free address for a host among the hosts.
    pub fn free_link(&self) -> Result<std::net::Ipv4Addr> {
        let taken = |address: &std::net::Ipv4Addr| {
            self.hosts.values().any(|host| host.link.as_ref().is_some_and(|link| link.address == *address))
        };
        links().hosts().find(|address| !taken(address)).ok_or_else(|| DomainError::Full(LINKS.into()))
    }

    /// Whom a host talks to, to reach all others it can: directly if one of the two can be reached from everywhere, else
    /// through one host that can – a gateway before others. That one reads what it passes on.
    pub fn peers(&self, id: &str) -> Vec<Peer<'_>> {
        let linked = |host: &&Host| host.link.as_ref().is_some_and(|link| link.key.is_some());
        let Some(this) = self.hosts.get(id).filter(linked) else { return Vec::new() };
        let others: Vec<&Host> = self.hosts.values().filter(linked).filter(|host| host.id != id).collect();
        let (near, far): (Vec<&Host>, Vec<&Host>) = others.into_iter().partition(|host| this.open() || host.open());
        let relay = near.iter().filter(|host| host.open()).min_by_key(|host| host.driver != Driver::Gateway);
        let relay = relay.map(|host| host.id.clone());
        let peer = |host| Peer { host, reaches: vec![host] };
        let mut peers: Vec<Peer<'_>> = near.into_iter().map(peer).collect();
        if let Some(peer) = peers.iter_mut().find(|peer| Some(&peer.host.id) == relay.as_ref()) {
            peer.reaches.extend(far);
        }
        peers
    }

    /// The machines that link themselves to the others, with their keys: those no hypervisor has in its networks.
    pub fn roaming(&self) -> impl Iterator<Item = (&Vm, &str)> {
        self.guests.values().filter_map(|guest| {
            let vm = self.vms.get(guest.vm.as_ref()?).filter(|vm| !vm.interfaces.is_empty())?;
            let host = vm.host.as_ref().and_then(|host| self.hosts.get(host));
            let alone = host.is_none_or(|host| host.driver != Driver::Hypervisor);
            let key = guest.link_key.as_deref()?;
            alone.then_some((vm, key))
        })
    }

    /// The host those machines go to: one that is reached from everywhere, a gateway before others.
    pub fn entry(&self) -> Option<&Host> {
        let ready = |host: &&Host| host.open() && host.link.as_ref().is_some_and(|link| link.key.is_some());
        self.hosts.values().filter(ready).min_by_key(|host| host.driver != Driver::Gateway)
    }

    fn check_network(&self, network: &Network) -> Checked {
        unique(&network.name, &network.id, self.networks.iter().map(|(id, n)| (id, &n.name))).at("name")?;
        if network.cidr.overlaps(&links()) {
            return misfit("cidr", DomainError::Overlap("the hosts".into()));
        }
        if network.cidr.overlaps(&device_range()) {
            return misfit("cidr", DomainError::Overlap("the devices".into()));
        }
        let others = self.networks.values().filter(|other| other.id != network.id);
        if let Some(other) = others.into_iter().find(|other| other.cidr.overlaps(&network.cidr)) {
            return misfit("cidr", DomainError::Overlap(other.name.clone()));
        }
        for interface in self.vms.values().flat_map(|vm| &vm.interfaces).filter(|i| i.network == network.id) {
            if !network.cidr.usable(interface.address) {
                return misfit("cidr", DomainError::Address(interface.address, network.name.clone()));
            }
        }
        Ok(())
    }

    fn check_vm(&self, vm: &Vm) -> Checked {
        unique(&vm.name, &vm.id, self.vms.iter().map(|(id, v)| (id, &v.name))).at("name")?;
        if vm.system == System::Macos && vm.arch != Arch::Aarch64 {
            return misfit("arch", DomainError::MacOs);
        }
        if !(1..=256).contains(&vm.cpus) {
            return misfit("cpus", DomainError::Size("a machine has 1 to 256 processors"));
        }
        if !(512..=16 * 1024 * 1024).contains(&vm.memory_mib) {
            return misfit("memory_mib", DomainError::Size("a machine has 512 MiB to 16 TiB of memory"));
        }
        if !(1..=1024 * 1024).contains(&vm.disk_gib) {
            return misfit("disk_gib", DomainError::Size("a machine has 1 GiB to 1 PiB of disk"));
        }
        if let Some(id) = &vm.host {
            let host = missing(self.hosts.get(id), "host", id).at("host")?;
            if !host.runs(vm.system, vm.arch) {
                return misfit("host", DomainError::Host(host.name.clone()));
            }
        }
        for (at, interface) in vm.interfaces.iter().enumerate() {
            let network = missing(self.networks.get(&interface.network), "network", &interface.network);
            let network = network.at(&format!("networks.{at}"))?;
            let twice = vm.interfaces[..at].iter().any(|other| other.network == interface.network);
            let taken = self.addresses(&network.id, &vm.id).any(|address| address == interface.address);
            if twice || taken || !network.cidr.usable(interface.address) {
                let error = DomainError::Address(interface.address, network.name.clone());
                return misfit(format!("networks.{at}"), error);
            }
        }
        if vm.interfaces.is_empty() {
            // A rule for it would allow nothing any more, without a word.
            self.check_unruled(&Side::Vm { id: vm.id.clone() }).at(NETWORKS)?;
        }
        if let Some(at) = vm.ssh_keys.iter().enumerate().position(|(at, key)| at >= 64 || !ssh_key(key)) {
            return misfit(format!("ssh_keys.{at}"), DomainError::SshKey);
        }
        self.check_ways(vm)?;
        self.check_ports(vm)?;
        self.check_leaves(vm)?;
        if let Some(name) = vm.recipe.as_ref().filter(|name| !recipe(name)) {
            return misfit("recipe", DomainError::Recipe(name.clone()));
        }
        let needs = |field, what| misfit(field, DomainError::Power(vm.name.clone(), what));
        match vm.power {
            Some(_) if vm.host.is_none() => needs("host", "a host"),
            Some(_) if vm.recipe.is_none() => needs("recipe", "a recipe"),
            _ => Ok(()),
        }
    }

    /// The addresses in a network other machines than `except` have.
    fn addresses<'a>(&'a self, network: &'a str, except: &'a str) -> impl Iterator<Item = std::net::Ipv4Addr> + 'a {
        let others = self.vms.values().filter(move |vm| vm.id != except);
        others.flat_map(|vm| &vm.interfaces).filter(move |i| i.network == network).map(|i| i.address)
    }

    /// The first free address of a network for the machine `vm`.
    pub fn free_address(&self, network: &str, vm: &str) -> Result<std::net::Ipv4Addr> {
        let found = missing(self.networks.get(network), "network", network)?;
        let taken: std::collections::BTreeSet<_> = self.addresses(network, vm).collect();
        found.cidr.hosts().find(|a| !taken.contains(a)).ok_or_else(|| DomainError::Full(found.name.clone()))
    }

    /// The first free network of `10.10.0.0/16` in steps of /24 – what a new network gets when nobody says.
    pub fn free_cidr(&self) -> Result<Cidr> {
        let free = |cidr: &Cidr| !self.networks.values().any(|network| network.cidr.overlaps(cidr));
        let mut all = (0..=255).filter_map(|n| format!("10.10.{n}.0/24").parse().ok());
        all.find(free).ok_or_else(|| DomainError::Full("10.10.0.0/16".into()))
    }

    /// Takes a change in.
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::NetworkSet { network } => drop(self.networks.insert(network.id.clone(), network)),
            Change::VmSet { vm } => drop(self.vms.insert(vm.id.clone(), vm)),
            Change::RuleSet { rule } => drop(self.rules.insert(rule.id.clone(), rule)),
            Change::RuleRemoved { id } => drop(self.rules.remove(&id)),
            Change::RecordSet { record } => drop(self.records.insert(record.id.clone(), record)),
            Change::RecordRemoved { id } => drop(self.records.remove(&id)),
            Change::TransferSet { transfer } => drop(self.transfers.insert(transfer.id.clone(), transfer)),
            Change::TransferRemoved { id } => drop(self.transfers.remove(&id)),
            Change::CopySet { copy } => drop(self.copies.insert(copy.id.clone(), copy)),
            Change::CopyRemoved { id } => drop(self.copies.remove(&id)),
            Change::DynamicSet { dynamic } => drop(self.dynamics.insert(dynamic.id.clone(), dynamic)),
            Change::DynamicRemoved { id } => drop(self.dynamics.remove(&id)),
            Change::UpdatesSet { updates } => self.updates = updates,
            Change::AnnouncementSet { announcement } => {
                drop(self.announcements.insert(announcement.id.clone(), announcement));
            }
            Change::AnnouncementRemoved { id } => drop(self.announcements.remove(&id)),
            Change::RedirectSet { redirect } => drop(self.redirects.insert(redirect.id.clone(), redirect)),
            Change::RedirectRemoved { id } => drop(self.redirects.remove(&id)),
            Change::VpnSet { vpn } => self.vpn = vpn,
            Change::DeviceSet { device } => drop(self.devices.insert(device.id.clone(), device)),
            Change::DeviceRemoved { id } => {
                self.devices.remove(&id);
                self.drop_rules(&Side::Device { id });
            }
            Change::HostSet { host } => {
                self.number_servers(&host.id, &host.zones);
                self.hosts.insert(host.id.clone(), host);
            }
            Change::GuestSet { guest } => drop(self.guests.insert(guest.id.clone(), guest)),
            Change::Moved { id, place } => drop(self.places.insert(id, place)),
            Change::GuestRemoved { id } => drop(self.guests.remove(&id)),
            Change::HostAgentSet { host, key } => drop(self.host_agents.insert(host, key)),
            Change::HostAgentRemoved { host } => drop(self.host_agents.remove(&host)),
            Change::HomeSet { host } => self.home = Some(host),
            Change::ConsolesSet { vm: None, on } => self.consoles_off = !on,
            Change::ConsolesSet { vm: Some(vm), on: true } => drop(self.no_console.remove(&vm)),
            Change::ConsolesSet { vm: Some(vm), on: false } => drop(self.no_console.insert(vm)),
            Change::ConsoleOpened { session, vm } => drop(self.consoles.insert(session, vm)),
            Change::ConsoleClosed { session, .. } => drop(self.consoles.remove(&session)),
            Change::Many { changes } => changes.into_iter().for_each(|change| self.apply(change)),
            Change::NetworkRemoved { id } => {
                self.networks.remove(&id);
                self.places.remove(&id);
                self.drop_rules(&Side::Network { id });
            }
            Change::HostRemoved { id } => {
                self.number_servers(&id, &[]);
                self.hosts.remove(&id);
                self.host_agents.remove(&id);
                self.home = self.home.take().filter(|home| *home != id);
                self.places.remove(&id);
            }
            Change::VmRemoved { id } => {
                self.vms.remove(&id);
                self.no_console.remove(&id);
                self.places.remove(&id);
                for guest in self.guests.values_mut().filter(|guest| guest.vm.as_ref() == Some(&id)) {
                    guest.vm = None;
                }
                self.drop_rules(&Side::Vm { id });
            }
        }
    }
}

#[cfg(test)]
mod tests;
