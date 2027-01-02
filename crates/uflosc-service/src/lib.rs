// SPDX-License-Identifier: AGPL-3.0-or-later
//! The workspace of uflosc: every command and query. The terminal interface, the API and the command line work
//! through it only – never with the store or the domain on their own.
//!
//! What should be is in the journal. What is – who reported when, and which invites are open – is in memory only: a
//! restart asks the agents again, and closes the invites.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub use crate::console::Console;
pub use crate::dynamic::{Outcome, Reported, Said, Stranger};
use crate::events::Events;
pub use crate::events::{Event, EventAbout, EventState};
pub use crate::foreign::{ASKED, Asked, Foreign};
pub use crate::lookup::{Above, Answer, Delegation, Handed, Leads, Question, Vouched, WayLeads};
pub use crate::tsig::Secret;
pub use crate::zones::Trust;
use crate::zones::{Content, Zones};
use kernoid_core::{Sha256Hash, uuid7};
use kernoid_crypt::pq::HybridKeys;
use serde::{Deserialize, Serialize};
use uflosc_core::{
    Apart, Arch, Change, Cloud, Copied, Description, Device, DomainError, Driver, Guest, Host, HostSystem, Interface,
    Link, Misfit, Network, Picture, Place, Power, Preview, Problems, Rule, System, Transfer, TsigAlgorithm, TsigKey,
    Vm,
};
use uflosc_protocol::{
    AGENT, Allowed, Attached, CLOCK_SKEW_MS, CopyState, Door, Elsewhere, Envelope, Facts, HOST, HOST_REPORT_EVERY_S,
    Here, HostFacts, HostJoin, HostOrders, HostReport, HostWelcome, Join, LinkOrders, Machine, MachineLink,
    MachineNetwork, Neighbour, Orders, Peer, Phase, Placed, ProtocolError, REPORT_EVERY_S, Record, Report, Rules, Seen,
    Service, Settings, Side, Signed, Told, Tried, UPDATES_PORT, Wanted, Welcome, Zone, key_text, new_secret,
};
use uflosc_store::{Applied, Journal, StoreError};
use vpn::NO_LOGIN;

pub use announce::{NewProvider, Password};
pub use place::{Found, FoundBy};
pub use uflosc_protocol::Invite;
pub use uflosc_store::{Addresses, Entry, now_ms};
pub use vpn::{Lacks, WayIn};

/// Why a command did not happen.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// What was asked is not valid.
    #[error(transparent)]
    Invalid(#[from] DomainError),
    /// The same, and it is known what in the request it is about.
    #[error("{error}")]
    Field {
        /// As the API calls it, such as `ways.0.name`.
        field: String,
        /// Why it is not valid.
        error: DomainError,
    },
    /// A description that cannot be a plan.
    #[error(transparent)]
    Description(#[from] Problems),
    /// A description that is not applied, because it would do something else than what was shown.
    #[error("this is not what the preview showed: the cloud or the text has changed since – look at a new one")]
    Changed,
    /// Machines that would go without anybody naming them.
    #[error("these machines would be removed, and have to be named for that: {0}")]
    Unnamed(String),
    /// The store.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A message of an agent.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Whoever asks may not.
    #[error("this needs the role {0}")]
    Forbidden(&'static str),
    /// An agent whose invite is not open, or who is not a guest (any more).
    #[error("{0}")]
    Refused(&'static str),
    /// Something that does not go now, as things are.
    #[error("{0}")]
    Conflict(&'static str),
}

impl From<Misfit> for AppError {
    fn from(Misfit { field, error }: Misfit) -> Self {
        match field {
            Some(field) => AppError::Field { field, error },
            None => AppError::Invalid(error),
        }
    }
}

type Result<T> = std::result::Result<T, AppError>;

/// What somebody may do. In kernoid these are the roles `viewer`, `operator` and `admin` of uflosc's project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Sees the cloud.
    Viewer,
    /// Changes networks and machines.
    Operator,
    /// Also hosts, and which agents belong to the cloud.
    Admin,
}

impl Role {
    /// Its name in kernoid.
    pub fn name(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Operator => "operator",
            Role::Admin => "admin",
        }
    }
}

/// Who asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// Who it is in the journal: the subject of the login, or `local`.
    pub id: String,
    /// What to call them.
    pub name: Option<String>,
    /// Their address, if the login says it. It does not get into the journal.
    pub email: Option<String>,
    /// What they may do.
    pub role: Role,
}

impl Actor {
    /// Whoever sits at the device, without a login.
    pub fn local() -> Self {
        Actor { id: "local".into(), name: None, email: None, role: Role::Admin }
    }

    /// Whether they may open the consoles of machines, where they are root: every admin, and nobody else.
    pub fn opens_consoles(&self) -> bool {
        self.role >= Role::Admin
    }

    fn needs(&self, role: Role) -> Result<()> {
        if self.role >= role { Ok(()) } else { Err(AppError::Forbidden(role.name())) }
    }
}

/// An invite that is still open.
#[derive(Debug, Clone)]
struct Open {
    secret: String,
    until_ms: u64,
    vm: Option<String>,
    /// For the agent on this host, not for one in a machine.
    host: Option<String>,
}

/// What an agent said last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    /// When, in milliseconds since 1970, by the cloud's clock.
    pub seen_ms: u64,
    /// The machine.
    pub facts: Facts,
    /// Whether it has applied the settings it should have.
    pub settled: bool,
    /// Why not, if it says so.
    pub problem: Option<String>,
    /// The time in the report, by the agent's clock: the next has to be later.
    reported_ms: u64,
}

impl Presence {
    /// Whether the agent has missed at most two reports.
    pub fn online(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.seen_ms) <= 3 * REPORT_EVERY_S * 1000
    }
}

/// What the agent on a host said last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPresence {
    /// When, in milliseconds since 1970, by the cloud's clock.
    pub seen_ms: u64,
    /// The host.
    pub facts: HostFacts,
    /// The machines the agent made there.
    pub machines: Vec<Machine>,
    /// What secrets for it are sealed to; none: it takes none.
    receiving: Option<String>,
    /// What the keys of consoles are sealed to; none: its agent cannot open any.
    consoles: Option<String>,
    /// The serial numbers of its zones.
    serials: BTreeMap<String, u32>,
    /// How it is doing with the zones it fetches from elsewhere; none: its agent cannot.
    pub copies: Option<Vec<CopyState>>,
    /// Where it is, by itself.
    here: Option<Here>,
    /// From where others talk to it.
    seen: Vec<Seen>,
    /// Where it tried whether others get in.
    tried: Vec<Tried>,
    /// What it told providers elsewhere.
    told: Vec<Told>,
    /// What the name of the designer has to say in DNS for its certificate.
    challenge: Option<String>,
    reported_ms: u64,
}

impl HostPresence {
    /// Whether the agent has missed at most two reports.
    pub fn online(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.seen_ms) <= 3 * HOST_REPORT_EVERY_S * 1000
    }

    /// Whether its agent lets others fetch zones with a key.
    pub fn keeps_keys(&self) -> bool {
        self.receiving.is_some()
    }
}

/// How long the code of a preview is: it is against mistakes, not against somebody who may change the cloud anyway.
const CODE_LENGTH: usize = 12;

/// The most hours an invite is open.
pub const INVITE_HOURS_MAX: u64 = 24 * 7;

/// One workspace: the cloud and what can be done with it.
#[derive(Debug)]
pub struct Workspace {
    journal: Journal,
    cloud: Cloud,
    invites: BTreeMap<String, Open>,
    presence: BTreeMap<String, Presence>,
    hosts: BTreeMap<String, HostPresence>,
    applied: Option<Applied>,
    zones: Zones,
    /// What is known of name servers elsewhere, by zone and name.
    foreign: BTreeMap<(String, String), Foreign>,
    /// What DNS out there says of the names in the plan.
    lookups: lookup::Lookups,
    /// The keys as the hosts have them.
    handed: tsig::Handed,
    /// What devices that report their address did last.
    devices: dynamic::Devices,
    /// The hosts whose address changes.
    followed: place::Followed,
    events: Events,
    /// Where the management layer listens for people who log in.
    designer: Option<std::net::SocketAddr>,
    /// The devices that were put out, until their host has let go of them.
    put_out: Vec<vpn::PutOut>,
}

/// A key somebody may fetch a zone with, as it is asked for.
#[derive(Debug, Clone, Default)]
pub struct NewKey {
    /// Its name; none: one is made up. One that is there already is kept as it is, unless it gets another secret.
    pub name: Option<String>,
    /// What it is for; none: HMAC with SHA-256.
    pub algorithm: Option<TsigAlgorithm>,
    /// The secret somebody else made; none: a new one is made here.
    pub secret: Option<Secret>,
}

/// The secrets that were made, by the names of their keys.
pub type Made = Vec<(String, Secret)>;

/// A new id.
pub fn new_id() -> String {
    uuid7(now_ms())
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

/// The hosts that lead to a machine from outside, each with the port they reach there.
fn led(vm: &Vm) -> impl Iterator<Item = (&str, u16)> {
    let ways = vm.ways.iter().map(|way| (way.host.as_str(), way.port));
    ways.chain(vm.ports.iter().map(|port| (port.host.as_str(), port.inside)))
}

impl Workspace {
    fn with(mut journal: Journal, cloud: Cloud) -> Self {
        let applied = journal.take_applied();
        let (invites, presence, hosts) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        Workspace {
            journal,
            cloud,
            invites,
            presence,
            hosts,
            applied,
            zones: Zones::default(),
            foreign: BTreeMap::new(),
            lookups: lookup::Lookups::default(),
            handed: tsig::Handed::default(),
            devices: dynamic::Devices::default(),
            followed: place::Followed::default(),
            events: Events::default(),
            designer: None,
            put_out: Vec::new(),
        }
    }

    /// A new, empty workspace in memory.
    pub fn new() -> Self {
        Self::with(Journal::memory(), Cloud::default())
    }

    /// The workspace kept in `folder`, made if it is not there.
    pub fn open(folder: &Path) -> Result<Self> {
        let (journal, cloud) = Journal::open(folder)?;
        let mut workspace = Self::with(journal, cloud);
        workspace.close_all_consoles()?;
        Ok(workspace)
    }

    /// The cloud as it should be.
    pub fn cloud(&self) -> &Cloud {
        &self.cloud
    }

    /// What the agents said last, by guest.
    pub fn presence(&self) -> &BTreeMap<String, Presence> {
        &self.presence
    }

    /// What the agents on the hosts said last, by host.
    pub fn host_presence(&self) -> &BTreeMap<String, HostPresence> {
        &self.hosts
    }

    /// The identity of the cloud's key.
    pub fn identity(&self) -> String {
        self.keys().verifying().id().to_string()
    }

    fn keys(&self) -> &HybridKeys {
        self.journal.cloud_keys()
    }

    /// The latest changes, newest first.
    pub fn history(&self, most: usize) -> Vec<(u64, Entry)> {
        self.journal.latest(most)
    }

    /// The latest changes before the one with this number, newest first: the number, when, and what.
    pub fn history_before(&self, before: Option<u64>, most: usize) -> Vec<(u64, u64, Entry)> {
        self.journal.page(before, most)
    }

    /// What happened by itself after the event with this number, oldest first: at most the latest `most`. Also says who
    /// has not reported in time until now.
    pub fn events(&mut self, after: u64, most: usize) -> Vec<Event> {
        self.look_for_missing(now_ms());
        self.events.after(after, most)
    }

    fn look_for_missing(&mut self, now_ms: u64) {
        for (host, presence) in self.hosts.iter().filter(|(_, presence)| !presence.online(now_ms)) {
            let due_ms = presence.seen_ms + 3 * HOST_REPORT_EVERY_S * 1000;
            self.events.missed(due_ms, Some(host), (EventAbout::Host, host.clone()));
        }
        for (guest, presence) in self.presence.iter().filter(|(_, presence)| !presence.online(now_ms)) {
            let due_ms = presence.seen_ms + 3 * REPORT_EVERY_S * 1000;
            self.events.missed(due_ms, None, (EventAbout::Guest, guest.clone()));
        }
    }

    /// What something in the cloud is or was called; its id if nobody knows.
    pub fn name_of(&self, id: &str) -> String {
        self.cloud.name_of(id).or_else(|| self.journal.gone(id).cloned()).unwrap_or_else(|| id.to_owned())
    }

    /// What to call whoever made a change: a person, or a system that joined; none: nobody knows.
    pub fn who(&self, by: &str) -> Option<String> {
        let system = || self.cloud.name_of(by).or_else(|| self.journal.gone(by).cloned());
        self.journal.person(by).cloned().or_else(system)
    }

    /// Which version of something in the plan this is: it changes with everything a request can write into it, and not when
    /// a machine is asked to run or an agent says its key.
    pub fn revision(&self, id: &str) -> Option<String> {
        let cloud = &self.cloud;
        let text = if let Some(network) = cloud.networks.get(id) {
            serde_json::to_vec(network)
        } else if let Some(vm) = cloud.vms.get(id) {
            serde_json::to_vec(&Vm { power: None, ..vm.clone() })
        } else if let Some(rule) = cloud.rules.get(id) {
            serde_json::to_vec(rule)
        } else if let Some(record) = cloud.records.get(id) {
            serde_json::to_vec(record)
        } else if let Some(transfer) = cloud.transfers.get(id) {
            serde_json::to_vec(transfer)
        } else if let Some(copy) = cloud.copies.get(id) {
            serde_json::to_vec(copy)
        } else if let Some(dynamic) = cloud.dynamics.get(id) {
            serde_json::to_vec(dynamic)
        } else if let Some(announcement) = cloud.announcements.get(id) {
            serde_json::to_vec(announcement)
        } else if let Some(redirect) = cloud.redirects.get(id) {
            serde_json::to_vec(redirect)
        } else if let Some(device) = cloud.devices.get(id) {
            serde_json::to_vec(device)
        } else {
            let host = cloud.hosts.get(id)?;
            serde_json::to_vec(&(Host { link: None, ..host.clone() }, host.link.as_ref().map(|link| &link.endpoint)))
        };
        let hash = Sha256Hash::of(&text.expect("what is in the plan is JSON")).to_string();
        Some(hash.rsplit(':').next().unwrap_or_default().chars().take(CODE_LENGTH).collect())
    }

    /// Makes a change: checked, written, then applied. Every way to change the cloud ends here.
    pub fn change(&mut self, actor: &Actor, change: Change) -> Result<()> {
        // Several at once are of networks, machines, rules and redirects only: the domain takes no others.
        actor.needs(match change {
            Change::HostSet { .. } | Change::HostRemoved { .. } => Role::Admin,
            // Whoever says where the mail of a domain goes can take over what is reset by mail.
            Change::RecordSet { .. } | Change::RecordRemoved { .. } => Role::Admin,
            Change::TransferSet { .. } | Change::TransferRemoved { .. } => Role::Admin,
            Change::CopySet { .. } | Change::CopyRemoved { .. } => Role::Admin,
            Change::DynamicSet { .. } | Change::DynamicRemoved { .. } | Change::UpdatesSet { .. } => Role::Admin,
            Change::AnnouncementSet { .. } | Change::AnnouncementRemoved { .. } => Role::Admin,
            Change::GuestSet { .. } | Change::GuestRemoved { .. } => Role::Admin,
            Change::HostAgentSet { .. } | Change::HostAgentRemoved { .. } | Change::HomeSet { .. } => Role::Admin,
            Change::ConsolesSet { .. } | Change::ConsoleOpened { .. } => Role::Admin,
            Change::VpnSet { .. } | Change::DeviceSet { .. } | Change::DeviceRemoved { .. } => Role::Admin,
            _ if self.lets_devices(&change) => Role::Admin,
            _ => Role::Operator,
        })?;
        if matches!(change, Change::VpnSet { vpn: Some(_) }) && self.designer.is_none() {
            return Err(AppError::Conflict(NO_LOGIN));
        }
        self.write(&actor.id, change)?;
        // The change is made, whether or not somebody's name can be kept.
        if let Some(name) = &actor.name {
            let _ = self.journal.call(&actor.id, name);
        }
        Ok(())
    }

    /// Whether a change is about what a device of somebody reaches, also as one of several.
    fn lets_devices(&self, change: &Change) -> bool {
        let of = |rule: &Rule| {
            [&rule.from, &rule.to].into_iter().any(|side| matches!(side, uflosc_core::Side::Device { .. }))
        };
        let before = |id: &String| self.cloud.rules.get(id).is_some_and(of);
        match change {
            Change::RuleSet { rule } => of(rule) || before(&rule.id),
            Change::RuleRemoved { id } => before(id),
            Change::Many { changes } => changes.iter().any(|change| self.lets_devices(change)),
            _ => false,
        }
    }

    /// Says where the management layer listens for people, if they have to log in there: devices get that and nothing without
    /// a login.
    pub fn offer(&mut self, designer: Option<std::net::SocketAddr>) {
        self.designer = designer;
    }

    /// Whether devices can be offered the designer at all.
    pub fn is_offered(&self) -> bool {
        self.designer.is_some()
    }

    fn write(&mut self, by: &str, change: Change) -> Result<()> {
        self.cloud.look_over(&change)?;
        self.journal.append(&Entry { change: change.clone(), by: by.to_owned() })?;
        let text = matches!(change, Change::Many { .. });
        self.journal.goes(&self.cloud, &change);
        self.put_out(&change);
        self.cloud.apply(change);
        if text {
            self.applied = Some(Applied { time_ms: now_ms(), cloud: self.cloud.clone() });
        }
        self.presence.retain(|id, _| self.cloud.guests.contains_key(id));
        self.hosts.retain(|id, _| self.cloud.host_agents.contains_key(id));
        self.forget_devices();
        self.events.wait_for(|about, id| match about {
            EventAbout::Guest => self.cloud.guests.contains_key(id),
            _ => self.cloud.host_agents.contains_key(id),
        });
        self.invites.retain(|_, open| {
            open.vm.as_ref().is_none_or(|vm| self.cloud.vms.contains_key(vm))
                && open.host.as_ref().is_none_or(|host| self.cloud.hosts.contains_key(host))
        });
        Ok(())
    }

    /// Makes or changes a host. `endpoint` is where every other host reaches it; `key` is the public key of its link, needed
    /// only if the host cannot reach the management layer without that link – otherwise its agent says it.
    pub fn set_host(
        &mut self,
        actor: &Actor,
        mut host: Host,
        endpoint: Option<String>,
        key: Option<String>,
    ) -> Result<Host> {
        let filled = |text: Option<String>| text.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());
        let (endpoint, key) = (filled(endpoint), filled(key));
        let before = self.cloud.hosts.get(&host.id).and_then(|host| host.link.clone());
        host.link = match before {
            _ if host.driver == Driver::Omaflake => None,
            Some(link) => Some(Link { address: link.address, key: key.or(link.key), endpoint }),
            None if endpoint.is_none() && key.is_none() => None,
            None => Some(Link { address: self.cloud.free_link()?, key, endpoint }),
        };
        self.change(actor, Change::HostSet { host: host.clone() })?;
        Ok(host)
    }

    /// Writes down the key the agent of a host says it has: it is the one who knows.
    fn take_link_key(&mut self, id: &str, key: &str) -> Result<()> {
        let Some(host) = self.cloud.hosts.get(id).filter(|host| host.driver != Driver::Omaflake) else { return Ok(()) };
        let link = match &host.link {
            Some(link) if link.key.as_deref() == Some(key) => return Ok(()),
            Some(link) => Link { key: Some(key.into()), ..link.clone() },
            None => Link { address: self.cloud.free_link()?, key: Some(key.into()), endpoint: None },
        };
        let host = Host { link: Some(link), ..host.clone() };
        self.write(id, Change::HostSet { host })
    }

    /// The machines placed on a host.
    fn on<'a>(&'a self, host: &'a str) -> impl Iterator<Item = &'a Vm> {
        self.cloud.vms.values().filter(move |vm| vm.host.as_deref() == Some(host))
    }

    /// How a host is linked to the others; none: nobody knows its key yet.
    fn link(&self, id: &str) -> Option<LinkOrders> {
        let link = self.cloud.hosts.get(id)?.link.as_ref().filter(|link| link.key.is_some())?;
        let mine: BTreeSet<&str> = self.on(id).flat_map(|vm| &vm.interfaces).map(|at| at.network.as_str()).collect();
        let (mut peers, mut elsewhere) = (Vec::new(), Vec::new());
        // The machines that link themselves are behind the host they go to.
        let entry = self.cloud.entry().map(|host| host.id.as_str());
        let roaming: Vec<(&Vm, &str)> = if entry.is_some() { self.cloud.roaming().collect() } else { Vec::new() };
        let mut known = |vm: &Vm, addresses: &mut Vec<std::net::Ipv4Addr>| {
            for at in &vm.interfaces {
                addresses.push(at.address);
                if mine.contains(at.network.as_str()) {
                    let (network, name) = (at.network.clone(), vm.name.clone());
                    elsewhere.push(Elsewhere { network, name, address: at.address });
                }
            }
        };
        if entry == Some(id) {
            for (vm, key) in &roaming {
                let mut addresses = Vec::new();
                known(vm, &mut addresses);
                peers.push(Peer { key: (*key).to_owned(), endpoint: None, addresses });
            }
        }
        if self.cloud.vpn.as_ref().is_some_and(|vpn| vpn.host == id) && self.takes_devices(id) {
            let device = |one: &Device| Peer { key: one.key.clone(), endpoint: None, addresses: vec![one.address] };
            peers.extend(self.cloud.devices.values().map(device));
        }
        for uflosc_core::Peer { host, reaches } in self.cloud.peers(id) {
            let Some(Link { key: Some(key), .. }) = &host.link else { continue };
            let mut addresses = Vec::new();
            for host in reaches {
                addresses.extend(host.link.as_ref().map(|link| link.address));
                self.on(&host.id).for_each(|vm| known(vm, &mut addresses));
                if entry == Some(host.id.as_str()) {
                    roaming.iter().for_each(|(vm, _)| known(vm, &mut addresses));
                }
                addresses.extend(self.behind(&host.id));
            }
            peers.push(Peer { key: key.clone(), endpoint: self.endpoint(host), addresses });
        }
        let (mut ways, mut doors, mut ports) = (Vec::new(), Vec::new(), Vec::new());
        for vm in self.cloud.vms.values() {
            let Some(at) = vm.interfaces.first() else { continue };
            for way in vm.ways.iter().filter(|way| way.host == id) {
                ways.push(uflosc_protocol::Way { name: way.name.clone(), address: at.address, port: way.port });
            }
            for port in vm.ports.iter().filter(|port| port.host == id) {
                let (outside, inside, proxy) = (port.outside, port.inside, port.proxy);
                ports.push(uflosc_protocol::Port { outside, address: at.address, inside, proxy });
            }
            // The host the machine is on, or that it links itself to, lets the others in.
            let behind = roaming.iter().find(|(roams, _)| roams.id == vm.id).map_or(vm.host.as_deref(), |_| entry);
            if behind != Some(id) {
                continue;
            }
            for (host, port) in led(vm).filter(|(host, _)| *host != id) {
                if let Some(link) = self.cloud.hosts.get(host).and_then(|host| host.link.as_ref()) {
                    let door = Door { from: link.address, to: at.address, port };
                    if !doors.contains(&door) {
                        doors.push(door);
                    }
                }
            }
        }
        let redirects = self.cloud.redirects.values().filter(|redirect| redirect.host == id);
        let redirect = |redirect: &uflosc_core::Redirect| uflosc_protocol::Redirect {
            names: redirect.names.clone(),
            target: redirect.target.clone(),
            path: redirect.path,
            permanent: redirect.permanent,
        };
        let mut orders = LinkOrders {
            address: link.address,
            peers,
            elsewhere,
            ways,
            redirects: redirects.map(redirect).collect(),
            doors,
            ports,
            zones: self.zones(id),
            copies: self.copies(id),
            updates: self.updates(id),
            changing: None,
            watched: vec![],
            tries: vec![],
            announcements: self.cloud.hosts.get(id).map(|host| self.announcements(host)).unwrap_or_default(),
            roaming: vec![],
            networks: vec![],
            leaving: self.leaving(id),
            let_out: self.let_out(id),
            devices: self.devices_at(id),
            designer: self.designer_at(id),
        };
        self.lookout(id, &mut orders);
        if entry == Some(id) {
            let at = || roaming.iter().flat_map(|(vm, _)| &vm.interfaces);
            orders.roaming = at().map(|at| at.address).collect();
            let networks: BTreeSet<&str> = at().map(|at| at.network.as_str()).collect();
            // In a closed one they reach each other through here only where a rule allows it.
            let networks = networks.into_iter().filter_map(|id| self.cloud.networks.get(id));
            let networks = networks.filter(|network| !network.closed);
            orders.networks = networks.map(|network| network.cidr.to_string()).collect();
        }
        Some(orders)
    }

    /// The way out of a host through another one, for the machines that take it. By their first networks: that is where a
    /// machine leaves.
    fn leaving(&self, id: &str) -> Option<uflosc_protocol::Leaving> {
        let through = self.on(id).find_map(|vm| vm.leaves_through.as_ref())?;
        let machines = self.on(id).filter(|vm| vm.leaves_through.is_some());
        let machines = machines.filter_map(|vm| Some(vm.interfaces.first()?.address)).collect();
        let through = self.cloud.hosts.get(through)?.link.as_ref().and_then(|link| link.key.clone());
        Some(uflosc_protocol::Leaving { through, machines })
    }

    /// The machines of others that leave through this host.
    fn let_out(&self, id: &str) -> Vec<std::net::Ipv4Addr> {
        let out = self.cloud.vms.values().filter(|vm| vm.leaves_through.as_deref() == Some(id) && vm.host.is_some());
        out.filter_map(|vm| Some(vm.interfaces.first()?.address)).collect()
    }

    /// Why a machine that is to leave through another host does not, as far as the agents say.
    pub fn leaves_problem(&self, vm: &Vm) -> Option<String> {
        let old = |id: Option<&String>| {
            let said = self.hosts.get(id?).filter(|said| said.facts.driver.is_some() && !said.facts.lets_out)?;
            self.cloud.hosts.get(id?).filter(|_| !said.facts.lets_out).map(|host| host.name.clone())
        };
        let through = vm.leaves_through.as_ref()?;
        let update = |name: String, until: &str| {
            format!("the agent of {name} is too old for that: update uflosc there. Until then {until}")
        };
        let here = old(vm.host.as_ref()).map(|name| update(name, "it leaves from there"));
        here.or_else(|| old(Some(through)).map(|name| update(name, "nothing of it gets out")))
    }

    /// How a machine links itself to the others; none: a hypervisor has it in its networks, or there is no way.
    fn machine_link(&self, vm: &Vm) -> Option<MachineLink> {
        self.cloud.roaming().find(|(roams, _)| roams.id == vm.id)?;
        let entry = self.cloud.entry()?;
        let (key, endpoint) = (entry.link.as_ref()?.key.clone()?, self.endpoint(entry)?);
        let network = |mine: &Interface| {
            let others = self.cloud.vms.values().filter(|other| other.id != vm.id);
            let there = |other: &Vm| {
                let at = other.interfaces.iter().find(|at| at.network == mine.network)?;
                Some(Neighbour { name: other.name.clone(), address: at.address })
            };
            let name = self.cloud.networks.get(&mine.network)?.name.clone();
            Some(MachineNetwork { name, address: mine.address, others: others.filter_map(there).collect() })
        };
        let mut networks: Vec<MachineNetwork> = vm.interfaces.iter().filter_map(network).collect();
        // Behind its own: whom it may reach in others, and who may reach it – the answers need a way too.
        let mut across: BTreeMap<&str, Vec<Neighbour>> = BTreeMap::new();
        for other in self.cloud.vms.values().filter(|other| uflosc_core::shared(vm, other).is_empty()) {
            let ruled = |from, to| self.cloud.rules_between(from, to).next().is_some();
            if let Some(at) = other.interfaces.first()
                && (ruled(vm, other) || ruled(other, vm))
            {
                let neighbour = Neighbour { name: other.name.clone(), address: at.address };
                across.entry(&at.network).or_default().push(neighbour);
            }
        }
        let address = vm.interfaces.first()?.address;
        networks.extend(across.into_iter().filter_map(|(id, others)| {
            Some(MachineNetwork { name: self.cloud.networks.get(id)?.name.clone(), address, others })
        }));
        let gateway = |(host, _): (&str, u16)| Some(self.cloud.hosts.get(host)?.link.as_ref()?.address);
        let mut gateways: BTreeSet<_> = led(vm).filter_map(gateway).collect();
        // Devices that may reach it get answers.
        gateways.extend(self.cloud.devices.values().filter(|one| self.reaches(one, vm)).map(|one| one.address));
        Some(MachineLink { key, endpoint, networks, gateways: gateways.into_iter().collect() })
    }

    /// The name servers of a zone: their names in it, the hosts they are, and whether they are to be asked.
    /// Others only trust what is signed: a host whose agent does not say it answers with signatures is not named yet, but
    /// for one nothing is known of – the management layer may just have started.
    pub fn name_servers<'a>(&'a self, zone: &'a str) -> impl Iterator<Item = (String, &'a Host, bool)> {
        self.cloud.servers_of(zone).filter_map(move |(name, host)| {
            let said = self.hosts.get(&host.id);
            // An agent that cannot look says nothing of its zones.
            let said = said.filter(|said| said.facts.driver.is_some());
            let ready = said.is_none_or(|said| said.facts.zones.iter().any(|there| there == zone));
            host.public().map(|_| (name, host, ready))
        })
    }

    /// What is known of the name servers of a zone that are no hosts of the cloud; none: nobody asked them yet.
    pub fn foreign_servers<'a>(&'a self, zone: &'a str) -> impl Iterator<Item = (&'a str, Option<&'a Foreign>)> {
        let known = move |server: &'a str| self.foreign.get(&(zone.to_owned(), server.to_owned()));
        self.cloud.foreign_servers(zone).map(move |server| (server, known(server)))
    }

    /// The name servers elsewhere it is time to ask.
    pub fn foreign_due(&self) -> Vec<Asked> {
        let due = |known: Option<&Foreign>| known.is_none_or(|known| known.due(now_ms()));
        self.cloud.name_servers.keys().flat_map(|zone| self.ask_foreign(zone, due)).collect()
    }

    /// The questions to the name servers elsewhere of one zone, of which `wanted` says whom to ask by what is known of them.
    pub fn ask_foreign(&self, zone: &str, wanted: impl Fn(Option<&Foreign>) -> bool) -> Vec<Asked> {
        let servers: Vec<&str> =
            self.foreign_servers(zone).filter(|(_, known)| wanted(*known)).map(|(server, _)| server).collect();
        if servers.is_empty() {
            return Vec::new();
        }
        let Ok(signer) = zones::signer(&self.keys().seed()[..], zone) else { return Vec::new() };
        servers.into_iter().filter_map(|server| Asked::new(&signer, zone, server)).collect()
    }

    /// Takes what came out of asking one.
    pub fn foreign_said(&mut self, asked: &Asked, problem: Option<String>) {
        let known = Foreign { asked_ms: now_ms(), problem };
        self.foreign.insert((asked.zone.clone(), asked.server.clone()), known);
        let cloud = &self.cloud;
        self.foreign.retain(|(zone, server), _| cloud.foreign_servers(zone).any(|there| there == server));
    }

    /// What the domain above a zone has to know for others to trust it.
    pub fn trust(&self, zone: &str) -> Option<Trust> {
        zones::trust(&self.keys().seed()[..], zone)
    }

    /// Everything in a zone, signed.
    fn signed(&self, zone: &str) -> Vec<Signed> {
        // What a name server elsewhere has fetched it only replaces with a higher serial: also if the clock here was set back.
        let served = self.hosts.values().filter_map(|host| host.serials.get(zone)).max().copied();
        self.zones.signed(&self.keys().seed()[..], zone, self.content(zone), now_ms() / 1000, served)
    }

    /// Everything in a zone.
    fn content(&self, zone: &str) -> Content {
        let servers = || self.name_servers(zone);
        let none = !servers().any(|(.., ready)| ready);
        let ways = self.cloud.web_names().filter(|(name, _)| uflosc_core::within(name, zone));
        // OPEN: a host that is reached at a name, not an address, is left out.
        let at = |name: &str, host: &Host| self.located(host).all().map(|at| (name.to_owned(), at)).collect::<Vec<_>>();
        let ways = ways.filter_map(|(name, host)| Some(at(name, self.cloud.hosts.get(host)?))).flatten();
        let named: Vec<String> = servers().map(|(name, ..)| name).collect();
        let written = self.cloud.records.values().filter(|record| uflosc_core::within(&record.name, zone));
        let written = written.map(|record| (record.name.clone(), record.data.clone())).chain(self.challenged(zone));
        Content {
            servers: servers()
                .filter(|(.., ready)| *ready || none)
                .flat_map(|(name, host, _)| at(&name, host))
                .collect(),
            // The name servers keep their names.
            ways: ways.filter(|(name, _)| !named.contains(name)).collect(),
            reported: self.reported_in(zone).collect(),
            moving: self.moving(zone),
            written: written.collect(),
        }
    }

    /// The zones of DNS a host answers for: every web address below them leads to the host that takes its requests, and
    /// what somebody wrote into them.
    fn zones(&self, id: &str) -> Vec<Zone> {
        let Some(host) = self.cloud.hosts.get(id) else { return Vec::new() };
        let Addresses { ipv4: Some(address), ipv6, .. } = self.located(host) else { return Vec::new() };
        let zone = |zone: &String| {
            let inside = self.cloud.web_names().filter(|(name, _)| uflosc_core::within(name, zone));
            // OPEN: a host that is reached at a name, not an address, is left out.
            let records = |(name, host): (&String, &String)| {
                let there = self.cloud.hosts.get(host).into_iter().flat_map(|host| self.located(host).all());
                there.map(|address| Record { name: name.clone(), address }).collect::<Vec<_>>()
            };
            let mut records: Vec<Record> = inside.flat_map(records).collect();
            records.extend(self.reported_in(zone).map(|(name, address)| Record { name, address }));
            // An agent from before the signatures names the name server itself, always `ns`. The names that were chosen and
            // entered above it does not know: so they are at least found there.
            if self.cloud.servers_of(zone).any(|(_, host)| host.name_servers.contains_key(zone)) {
                let servers = self.cloud.servers_of(zone);
                records.extend(servers.flat_map(|(name, host)| {
                    self.located(host).all().map(move |address| Record { name: name.clone(), address })
                }));
            }
            let (signed, transfers) = (self.signed(zone), self.transfers(id, zone));
            Zone { name: zone.clone(), address, ipv6, records, signed, transfers }
        };
        host.zones.iter().map(zone).collect()
    }

    /// Who may fetch a zone from a host. Whoever has a key that the host cannot take is left out: an address alone is not
    /// enough for them.
    fn transfers(&self, host: &str, zone: &str) -> Vec<uflosc_protocol::Transfer> {
        let receiving = self.hosts.get(host).and_then(|host| host.receiving.as_deref());
        let transfer = |transfer: &Transfer| {
            let key = |key| self.handed.to(&self.keys().seed()[..], host, receiving?, key);
            let keys = transfer.keys.iter().map(key).collect::<Option<Vec<_>>>()?;
            let (addresses, notify) = (transfer.addresses.clone(), transfer.notify.clone());
            Some(uflosc_protocol::Transfer { addresses, notify, keys })
        };
        self.cloud.transfers_of(zone).filter_map(transfer).collect()
    }

    /// Lets somebody elsewhere fetch a zone, or changes how. `keys` are all they are to have. Returns the secrets that were
    /// made here, by the names of their keys: nobody sees them again.
    pub fn set_transfer(&mut self, actor: &Actor, transfer: Transfer, keys: Vec<NewKey>) -> Result<(Transfer, Made)> {
        actor.needs(Role::Admin)?;
        let before = self.cloud.transfers.get(&transfer.id).map(|before| &before.keys[..]).unwrap_or_default();
        let (all, made) = self.make_keys(&transfer.zone, before, keys)?;
        let transfer = Transfer { keys: all, ..transfer };
        self.change(actor, Change::TransferSet { transfer: transfer.clone() })?;
        Ok((transfer, made))
    }

    /// The keys as they are to be, and the secrets that were made for that. Those known `before` stay if they are named.
    fn make_keys(&self, zone: &str, before: &[TsigKey], keys: Vec<NewKey>) -> Result<(Vec<TsigKey>, Made)> {
        let seed = self.keys().seed();
        let (mut all, mut made) = (Vec::new(), Vec::new());
        for (at, new) in keys.into_iter().enumerate() {
            let named = new.name.filter(|name| !name.is_empty());
            let known = before.iter().find(|key| Some(&key.name) == named.as_ref());
            let other = |key: &&TsigKey| new.algorithm.is_none_or(|algorithm| algorithm == key.algorithm);
            if let (Some(known), None) = (known.filter(other), &new.secret) {
                all.push(known.clone());
                continue;
            }
            // Not one that was there before: others may still have that.
            let made_up = || format!("k{}.{}", &new_id().replace('-', "")[20..], zone);
            let (name, algorithm) = (named.unwrap_or_else(made_up), new.algorithm.unwrap_or_default());
            let wrong = |error| AppError::Field { field: format!("keys.{at}.secret"), error };
            let secret = match new.secret {
                Some(secret) => secret,
                None => {
                    let secret = Secret::generate(algorithm).map_err(wrong)?;
                    made.push((name.clone(), secret.clone()));
                    secret
                }
            };
            all.push(tsig::sealed(&seed[..], &name, algorithm, &secret).map_err(wrong)?);
        }
        Ok((all, made))
    }

    /// Lets hosts fetch a zone that is managed elsewhere, or changes how. The same as [`Workspace::set_transfer`] goes for the
    /// keys.
    pub fn set_copy(&mut self, actor: &Actor, copy: Copied, keys: Vec<NewKey>) -> Result<(Copied, Made)> {
        actor.needs(Role::Admin)?;
        let before = self.cloud.copies.get(&copy.id).map(|before| &before.keys[..]).unwrap_or_default();
        let (all, made) = self.make_keys(&copy.zone, before, keys)?;
        let copy = Copied { keys: all, ..copy };
        self.change(actor, Change::CopySet { copy: copy.clone() })?;
        Ok((copy, made))
    }

    /// The zones a host fetches from elsewhere. One with a key that the host cannot take is left out.
    fn copies(&self, host: &str) -> Vec<uflosc_protocol::Copied> {
        let receiving = self.hosts.get(host).and_then(|host| host.receiving.as_deref());
        let ipv6 = self.cloud.hosts.get(host).and_then(|host| self.located(host).ipv6);
        let copy = |copy: &Copied| {
            let key = |key| self.handed.to(&self.keys().seed()[..], host, receiving?, key);
            let keys = copy.keys.iter().map(key).collect::<Option<Vec<_>>>()?;
            let (id, zone, from) = (copy.id.clone(), copy.zone.clone(), copy.from.clone());
            Some(uflosc_protocol::Copied { id, zone, ipv6, from, keys })
        };
        let here = self.cloud.copies.values().filter(|copy| copy.hosts.iter().any(|there| there == host));
        here.filter_map(copy).collect()
    }

    /// Where a host takes the reports of devices, and the management layer's place for them in the link between the hosts.
    fn updates(&self, host: &str) -> Option<uflosc_protocol::Way> {
        let updates = self.cloud.updates.as_ref().filter(|updates| updates.host == host)?;
        let home = self.cloud.hosts.get(self.cloud.home.as_ref()?)?.link.as_ref()?;
        Some(uflosc_protocol::Way { name: updates.name.clone(), address: home.address, port: UPDATES_PORT })
    }

    /// For the invite of a host whose key is in the plan: the way to the management layer through a link, and the
    /// address there. None: it has to reach the usual one.
    fn way_home(&self, id: &str) -> Option<(LinkOrders, std::net::Ipv4Addr)> {
        let home = self.cloud.hosts.get(self.cloud.home.as_ref().filter(|home| *home != id)?)?.link.as_ref()?.address;
        let mut link = self.link(id)?;
        link.elsewhere.clear();
        link.ways.clear();
        link.redirects.clear();
        link.doors.clear();
        link.ports.clear();
        link.zones.clear();
        link.copies.clear();
        link.updates = None;
        link.changing = None;
        link.watched.clear();
        link.tries.clear();
        link.announcements.clear();
        link.roaming.clear();
        link.networks.clear();
        link.leaving = None;
        link.let_out.clear();
        link.devices = None;
        link.designer = None;
        link.peers.retain_mut(|peer| {
            peer.addresses.retain(|address| *address == home);
            !peer.addresses.is_empty()
        });
        (!link.peers.is_empty()).then_some((link, home))
    }

    /// Makes a network; without addresses it gets the next free ones. In a `closed` one, machines need rules to reach each
    /// other. New machines are kept from what is around their host unless `outside` says otherwise.
    pub fn add_network(
        &mut self,
        actor: &Actor,
        name: &str,
        cidr: Option<uflosc_core::Cidr>,
        closed: bool,
        outside: Option<uflosc_core::Outside>,
    ) -> Result<Network> {
        let cidr = cidr.map_or_else(|| self.cloud.free_cidr(), Ok)?;
        let outside = outside.unwrap_or(uflosc_core::Outside::Internet);
        let network = Network { id: new_id(), name: name.trim().to_owned(), cidr, closed, outside };
        self.change(actor, Change::NetworkSet { network: network.clone() })?;
        Ok(network)
    }

    /// Makes or changes a machine and puts it into `networks`: it keeps the addresses it has and gets a free one in
    /// every other network. Whether it runs is asked with [`Workspace::power`] only.
    pub fn set_vm(&mut self, actor: &Actor, mut vm: Vm, networks: &[String]) -> Result<Vm> {
        vm.power = self.power_after(&vm)?;
        let before = self.cloud.vms.get(&vm.id).map(|vm| vm.interfaces.clone()).unwrap_or_default();
        vm.interfaces.clear();
        for (at, network) in networks.iter().enumerate() {
            if vm.interfaces.iter().any(|interface| interface.network == *network) {
                continue;
            }
            let kept = before.iter().find(|interface| interface.network == *network).map(|i| i.address);
            let address = kept.map_or_else(|| self.cloud.free_address(network, &vm.id), Ok);
            let address = address.map_err(|error| AppError::Field { field: format!("networks.{at}"), error })?;
            vm.interfaces.push(Interface { network: network.clone(), address });
        }
        self.change(actor, Change::VmSet { vm: vm.clone() })?;
        Ok(vm)
    }

    /// Whether a machine of the plan is on its host already, or may be.
    fn is_made(&self, vm: &Vm) -> bool {
        let (Some(power), Some(host)) = (vm.power, &vm.host) else { return false };
        match self.hosts.get(host) {
            _ if !self.cloud.host_agents.contains_key(host) => false,
            Some(presence) => power.on || presence.machines.iter().any(|machine| machine.id == vm.id),
            None => true,
        }
    }

    /// What would change if the text were the plan, and where things are not as planned today. Changes nothing.
    pub fn preview(&self, text: &Description) -> Result<Preview> {
        Ok(self.look(text)?.1)
    }

    /// The preview, and the picture of the same moment.
    pub fn picture(&self, text: &Description) -> Result<(Preview, Picture)> {
        let (after, preview) = self.look(text)?;
        Ok((preview, self.cloud.picture(&after)))
    }

    /// The cloud a text makes, and what is different in it.
    fn look(&self, text: &Description) -> Result<(Cloud, Preview)> {
        let made = self.cloud.vms.values().filter(|vm| self.is_made(vm)).map(|vm| vm.id.clone()).collect();
        let after = self.cloud.planned(text, &made, now_ms(), new_id)?;
        let mut preview = self.cloud.preview(&after, &made);
        // Without ids and times, which are new every time. The changes are in it because two ways can lead to the same
        // text: a machine with a new name, or another one.
        let all = (self.cloud.describe(), after.describe(), &preview.changes);
        let hash = Sha256Hash::of(&serde_json::to_vec(&all).expect("a description is JSON"));
        preview.code = hash.to_string().rsplit(':').next().unwrap_or_default().chars().take(CODE_LENGTH).collect();
        (preview.apart, preview.pending) = (self.apart(now_ms()), self.pending(now_ms()));
        Ok((after, preview))
    }

    /// Makes a text the plan: all of it at once, or nothing. Only what a preview has shown, whose code is `seen`. A machine
    /// that would go has to be named in `remove`; one in `start` that should run is asked to again.
    pub fn apply(
        &mut self,
        actor: &Actor,
        text: &Description,
        seen: &str,
        remove: &[String],
        start: &[String],
    ) -> Result<()> {
        actor.needs(Role::Operator)?;
        let (mut after, preview) = self.look(text)?;
        if preview.code != seen {
            return Err(AppError::Changed);
        }
        let gone = self.cloud.vms.values().filter(|vm| !after.vms.contains_key(&vm.id));
        let unnamed: Vec<_> = gone.filter(|vm| !remove.contains(&vm.name)).map(|vm| vm.name.clone()).collect();
        if !unnamed.is_empty() {
            return Err(AppError::Unnamed(unnamed.join(", ")));
        }
        for name in start {
            let vm = after.vms.values_mut().find(|vm| vm.name == *name);
            let vm = vm.ok_or_else(|| DomainError::Missing("machine", name.clone()))?;
            let needs = |what| Err(DomainError::Power(name.clone(), what).into());
            match vm.power {
                Some(Power { on: true, asked }) => {
                    if !vm.host.as_ref().is_some_and(|host| self.cloud.host_agents.contains_key(host)) {
                        return needs("an agent on its host");
                    }
                    vm.power = Some(Power { on: true, asked: (asked + 1).max(now_ms()) });
                }
                _ => return needs("running = true in the text"),
            }
        }
        let changes = self.cloud.steps_to(&after);
        // The second time in a row there is nothing to write. After changes in the designer there is, even if the text says
        // the same as they do: from here on it counts again.
        if changes.is_empty() && self.since_applied().is_some_and(|(_, since, _)| since.changes.is_empty()) {
            return Ok(());
        }
        self.change(actor, Change::Many { changes })
    }

    /// When a text was last made the plan, and what was changed since, in the designer or another way; none: never.
    pub fn since_applied(&self) -> Option<(u64, Preview, Picture)> {
        let applied = self.applied.as_ref()?;
        let (preview, picture) = self.cloud.since(&applied.cloud);
        Some((applied.time_ms, preview, picture))
    }

    /// What the hosts were told and have not done yet, as far as they have said. Those that are silent are [apart](Self::apart).
    fn pending(&self, now_ms: u64) -> Vec<Apart> {
        let mut pending = Vec::new();
        for (id, presence) in self.hosts.iter().filter(|(_, presence)| presence.online(now_ms)) {
            let Some(host) = self.cloud.hosts.get(id) else { continue };
            if self.ruled(id) == Some(false) {
                let note = "has not taken up the rules as they are now";
                pending.push(Apart { what: format!("host.{}", host.name), note: note.into() });
            }
            for vm in self.on(id) {
                let Some(power) = vm.power else { continue };
                let machine = presence.machines.iter().find(|machine| machine.id == vm.id);
                let note = match machine {
                    Some(Machine { doing: Some(doing), .. }) => doing.clone(),
                    Some(machine) if machine.answered >= power.asked && machine.phase != Phase::Working => continue,
                    _ if power.on => "is to start".into(),
                    _ => "is to stop".into(),
                };
                pending.push(Apart { what: format!("vm.{}", vm.name), note });
            }
        }
        pending.sort_by(|one, other| one.what.cmp(&other.what));
        pending
    }

    /// Where things are not as planned, as far as the hosts have said.
    fn apart(&self, now_ms: u64) -> Vec<Apart> {
        let mut apart = Vec::new();
        for host in self.cloud.hosts.values().filter(|host| self.cloud.host_agents.contains_key(&host.id)) {
            let note = match self.hosts.get(&host.id) {
                Some(presence) if presence.online(now_ms) => continue,
                Some(_) => "its agent is silent; what is said of its machines is from before",
                None => "its agent has not said anything since the management layer started",
            };
            apart.push(Apart { what: format!("host.{}", host.name), note: note.into() });
        }
        for vm in self.cloud.vms.values() {
            let (Some(power), Some(host)) = (vm.power, &vm.host) else { continue };
            let Some(presence) = self.hosts.get(host) else { continue };
            // One it has not answered yet is on its way.
            let there = presence.machines.iter().find(|machine| machine.id == vm.id);
            let Some(machine) = there.filter(|machine| machine.answered >= power.asked) else { continue };
            let how = match (power.on, machine.phase) {
                (true, Phase::Stopped) => "should run, and is off",
                (false, Phase::Running) => "should be off, and runs",
                (true, Phase::Missing) => "should run, and is not there",
                _ => continue,
            };
            let problem = machine.problem.as_ref().map(|problem| format!(" ({problem})")).unwrap_or_default();
            apart.push(Apart { what: format!("vm.{}", vm.name), note: format!("{how}{problem}") });
        }
        apart.sort_by(|one, other| one.what.cmp(&other.what));
        apart
    }

    /// The wish a changed machine keeps. What a machine is made of and where cannot change once its host may have made
    /// it: its data would stay behind on the old host, and a new, empty one would start on the other.
    fn power_after(&self, vm: &Vm) -> Result<Option<Power>> {
        let Some(before) = self.cloud.vms.get(&vm.id) else { return Ok(None) };
        let (Some(power), Some(_)) = (before.power, &before.host) else { return Ok(None) };
        if before.made_like(vm) {
            return Ok(Some(power));
        }
        if self.is_made(before) {
            const MADE: &str = "the machine is on its host already: host, system and recipe stay as they are";
            return Err(AppError::Conflict(MADE));
        }
        Ok(None)
    }

    /// Asks for a machine to run or to stop. The first time it is to run, its host makes it.
    pub fn power(&mut self, actor: &Actor, id: &str, on: bool) -> Result<Vm> {
        actor.needs(Role::Operator)?;
        let vm = self.cloud.vms.get(id).ok_or_else(|| DomainError::Missing("machine", id.to_owned()))?;
        let host = vm.host.as_ref().and_then(|host| self.cloud.hosts.get(host));
        if host.is_some_and(|host| !self.cloud.host_agents.contains_key(&host.id)) {
            return Err(DomainError::Power(vm.name.clone(), "an agent on its host").into());
        }
        if vm.power.is_none() && !on {
            return Err(AppError::Conflict("the machine was never started"));
        }
        let asked = vm.power.map_or(0, |power| power.asked + 1).max(now_ms());
        let vm = Vm { power: Some(Power { on, asked }), ..vm.clone() };
        self.change(actor, Change::VmSet { vm: vm.clone() })?;
        Ok(vm)
    }

    /// Moves something in the designer.
    pub fn place(&mut self, actor: &Actor, id: &str, place: Place) -> Result<()> {
        self.change(actor, Change::Moved { id: id.to_owned(), place })
    }

    /// Opens an invite for the agent on a host, to be used once within `hours`.
    pub fn invite_host(&mut self, actor: &Actor, url: &str, host: &str, hours: u64) -> Result<(Invite, u64)> {
        actor.needs(Role::Admin)?;
        self.cloud.hosts.get(host).ok_or_else(|| DomainError::Missing("host", host.to_owned()))?;
        let (mut invite, until_ms) = self.open_invite(url, None, Some(host.to_owned()), hours)?;
        if let Some((link, home)) = self.way_home(host) {
            let port = url.rsplit(':').next().and_then(|port| port.parse::<u16>().ok()).unwrap_or(80);
            invite.url = format!("http://{home}:{port}");
            invite.link = Some(link);
        }
        Ok((invite, until_ms))
    }

    /// For the computer the management layer runs on, when that is a hypervisor too: puts it into the plan under `name`,
    /// says that it is the home of the cloud, and opens an invite for its agent – none if an agent has joined there.
    pub fn invite_home(&mut self, url: &str, name: &str) -> Result<Option<Invite>> {
        let me = Actor::local();
        let home = self.cloud.home.as_ref().and_then(|home| self.cloud.hosts.get(home));
        let named = || self.cloud.hosts.values().find(|host| host.name == name);
        let host = match home.or_else(named) {
            Some(host) => host.id.clone(),
            None => {
                let arch = Arch::here().ok_or(AppError::Conflict("uflosc does not know this architecture"))?;
                let (id, name) = (new_id(), name.to_owned());
                let (system, driver) = (HostSystem::Linux, Driver::Hypervisor);
                self.set_host(
                    &me,
                    Host {
                        id,
                        name,
                        system,
                        arch,
                        driver,
                        link: None,
                        ipv6: None,
                        zones: vec![],
                        name_servers: BTreeMap::new(),
                        changing: None,
                    },
                    None,
                    None,
                )?
                .id
            }
        };
        if self.cloud.home.as_ref() != Some(&host) {
            self.change(&me, Change::HomeSet { host: host.clone() })?;
        }
        if self.cloud.host_agents.contains_key(&host) {
            return Ok(None);
        }
        Ok(Some(self.invite_host(&me, url, &host, INVITE_HOURS_MAX)?.0))
    }

    /// Opens an invite for one machine, to be used once within `hours`. With `vm`, the guest becomes that machine.
    pub fn invite(&mut self, actor: &Actor, url: &str, vm: Option<String>, hours: u64) -> Result<(Invite, u64)> {
        actor.needs(Role::Admin)?;
        if let Some(id) = &vm {
            self.cloud.vms.get(id).ok_or_else(|| DomainError::Missing("machine", id.clone()))?;
        }
        self.open_invite(url, vm, None, hours)
    }

    fn open_invite(
        &mut self,
        url: &str,
        vm: Option<String>,
        host: Option<String>,
        hours: u64,
    ) -> Result<(Invite, u64)> {
        let now = now_ms();
        self.invites.retain(|_, open| open.until_ms > now);
        let until_ms = now + hours.clamp(1, INVITE_HOURS_MAX) * 3_600_000;
        let (id, secret) = (new_id(), new_secret()?);
        self.invites.insert(id.clone(), Open { secret: secret.clone(), until_ms, vm, host });
        Ok((Invite { url: url.to_owned(), id, secret, cloud: self.keys().verifying().id(), link: None }, until_ms))
    }

    /// The machine a new guest is: the invite's, else the one of the same name nobody else is.
    fn machine_of(&self, invited: Option<String>, facts: &Facts) -> Option<String> {
        let free = |id: &String| !self.cloud.guests.values().any(|guest| guest.vm.as_ref() == Some(id));
        let named = || self.cloud.vms.values().find(|vm| vm.name == facts.name()).map(|vm| vm.id.clone());
        invited.or_else(|| named().filter(free))
    }

    /// The open invite the sender of a message has.
    fn invited(&self, id: &str, envelope: &Envelope) -> Result<&Open> {
        let open = self.invites.get(id).filter(|open| open.until_ms > now_ms() && envelope.proves(&open.secret));
        open.ok_or(AppError::Refused("the invite is not open (any more) – make a new one"))
    }

    /// Lets an agent in that has an open invite. A guest an invited machine had before is replaced.
    pub fn join(&mut self, envelope: &Envelope) -> Result<Envelope> {
        let asked: Join = envelope.peek()?;
        let open = self.invited(&asked.invite, envelope)?;
        if open.host.is_some() {
            return Err(AppError::Refused("this invite is for a host: use it with uflosc-host"));
        }
        let (join, key) = envelope.open::<Join>(AGENT)?;
        if !join.facts.is_short() {
            return Err(ProtocolError::Format.into());
        }
        let key = key_text(&key);
        let vm = self.machine_of(open.vm.clone(), &join.facts);
        let mine = |guest: &&Guest| guest.key == key;
        let id = self.cloud.guests.values().find(mine).map_or_else(new_id, |guest| guest.id.clone());
        let before = self.cloud.guests.values().find(|guest| guest.id != id && vm.is_some() && guest.vm == vm);
        if let Some(before) = before.map(|guest| guest.id.clone()) {
            self.write(&id, Change::GuestRemoved { id: before })?;
        }
        let link_key = self.cloud.guests.get(&id).and_then(|guest| guest.link_key.clone());
        let guest = Guest { id: id.clone(), name: join.facts.name().to_owned(), key, vm, link_key };
        self.write(&id, Change::GuestSet { guest })?;
        self.invites.remove(&asked.invite);
        Ok(Envelope::seal(&Welcome { guest: id, answers_ms: join.time_ms }, self.keys()))
    }

    /// The settings a guest should have; none while it is no machine of the cloud.
    fn settings(&self, guest: &Guest) -> Option<Settings> {
        let vm = self.cloud.vms.get(guest.vm.as_ref()?)?;
        Some(Settings { ssh_keys: vm.ssh_keys.clone(), link: self.machine_link(vm) })
    }

    /// Takes a report of a guest and answers with what it should be like.
    pub fn report(&mut self, envelope: &Envelope) -> Result<Envelope> {
        let asked: Report = envelope.peek()?;
        let guest = self.cloud.guests.get(&asked.guest).filter(|guest| guest.key == envelope.key);
        let guest = guest.ok_or(AppError::Refused("not a guest of this cloud (any more) – join again"))?;
        let (report, _) = envelope.open::<Report>(AGENT)?;
        let short = report.problem.as_ref().is_none_or(|problem| problem.len() <= 1000);
        if !report.facts.is_short() || !short {
            return Err(ProtocolError::Format.into());
        }
        let now = now_ms();
        if report.time_ms.abs_diff(now) > CLOCK_SKEW_MS {
            return Err(AppError::Refused("the machine's clock is more than five minutes off"));
        }
        if self.presence.get(&guest.id).is_some_and(|before| before.reported_ms >= report.time_ms) {
            return Err(AppError::Refused("a report from before the last one"));
        }
        let mut guest = guest.clone();
        let mut problem = report.problem;
        if let Some(key) = report.link_key.filter(|key| guest.link_key.as_ref() != Some(key)) {
            let new = Guest { link_key: Some(key), ..guest.clone() };
            match self.write(&new.id, Change::GuestSet { guest: new.clone() }) {
                Ok(()) => guest = new,
                Err(error) => problem = problem.or(Some(error.to_string())),
            }
        }
        let settings = self.settings(&guest);
        let settled =
            problem.is_none() && settings.as_ref().is_none_or(|settings| report.applied == Some(settings.revision()));
        let presence = Presence { seen_ms: now, settled, problem, reported_ms: report.time_ms, facts: report.facts };
        let orders = Orders { guest: guest.id.clone(), answers_ms: report.time_ms, settings };
        self.look_for_missing(now);
        let about = (EventAbout::Guest, guest.id.clone());
        let wrong = |presence: &Presence| presence.problem.iter().map(|text| (about.clone(), text.clone())).collect();
        let before = self.presence.get(&guest.id).map(wrong);
        self.events.heard(now, None, about.clone(), before.is_none());
        self.events.compare(now, None, &before.unwrap_or_default(), &wrong(&presence));
        self.presence.insert(guest.id.clone(), presence);
        Ok(Envelope::seal(&orders, self.keys()))
    }

    /// Lets the agent on a host in that has an open invite for it. The agent the host had before is replaced.
    pub fn join_host(&mut self, envelope: &Envelope) -> Result<Envelope> {
        let asked: HostJoin = envelope.peek()?;
        let open = self.invited(&asked.invite, envelope)?;
        let host = open.host.clone().ok_or(AppError::Refused("this invite is for a machine, not for a host"))?;
        let (join, key) = envelope.open::<HostJoin>(HOST)?;
        self.write(&host, Change::HostAgentSet { host: host.clone(), key: key_text(&key) })?;
        // What another agent said there does not count for this one.
        self.hosts.remove(&host);
        self.invites.remove(&asked.invite);
        Ok(Envelope::seal(&HostWelcome { host, answers_ms: join.time_ms }, self.keys()))
    }

    /// The networks of a machine.
    fn attached(&self, vm: &Vm) -> Vec<Attached> {
        let attached = |interface: &Interface| {
            let network = self.cloud.networks.get(&interface.network)?;
            let (id, name, cidr) = (network.id.clone(), network.name.clone(), network.cidr.to_string());
            Some(Attached { id, name, cidr, address: interface.address })
        };
        vm.interfaces.iter().filter_map(attached).collect()
    }

    /// The machines that were asked to run on a host.
    fn wanted(&self, host: &str) -> Vec<Wanted> {
        let here = self.on(host);
        let wanted = here.filter_map(|vm| {
            let (power, recipe) = (vm.power?, vm.recipe.clone()?);
            Some(Wanted {
                id: vm.id.clone(),
                name: vm.name.clone(),
                recipe,
                system: match vm.system {
                    System::Nixos => "nixos".into(),
                    System::Macos => "macos".into(),
                },
                cpus: vm.cpus,
                memory_mib: vm.memory_mib,
                disk_gib: vm.disk_gib,
                ssh_keys: vm.ssh_keys.clone(),
                networks: self.attached(vm),
                on: power.on,
                asked: power.asked,
            })
        });
        wanted.collect()
    }

    /// Who may reach whom, for a host that can enforce it: only a hypervisor. It finds its own machines in there.
    pub fn rules_for(&self, host: &str) -> Option<Rules> {
        let driver = self.cloud.hosts.get(host).map(|host| host.driver).filter(|driver| *driver != Driver::Omaflake)?;
        let side = |side: &uflosc_core::Side| match side.clone() {
            uflosc_core::Side::Network { id } => Side::Network { id },
            uflosc_core::Side::Vm { id } | uflosc_core::Side::Device { id } => Side::Machine { id },
        };
        let service = |service: &uflosc_core::Service| match *service {
            uflosc_core::Service::Tcp { from, to } => Service::Tcp { from, to },
            uflosc_core::Service::Udp { from, to } => Service::Udp { from, to },
            uflosc_core::Service::Ping => Service::Ping,
            uflosc_core::Service::All => Service::All,
        };
        let allowed = |rule: &uflosc_core::Rule| Allowed {
            from: side(&rule.from),
            to: side(&rule.to),
            services: rule.services.iter().map(service).collect(),
        };
        let open = self.cloud.networks.values().filter(|network| !network.closed);
        Some(Rules {
            open: open.map(|network| network.id.clone()).collect(),
            allowed: self.cloud.rules.values().map(allowed).collect(),
            elsewhere: self.elsewhere(host),
            // Nobody leaves the cloud through a gateway.
            outside: (driver == Driver::Hypervisor).then(|| self.outside()),
        })
    }

    /// What the networks let out of the cloud.
    fn outside(&self) -> uflosc_protocol::Outside {
        let those = |outside| {
            let networks = self.cloud.networks.values().filter(move |network| network.outside == outside);
            networks.map(|network| network.id.clone()).collect()
        };
        uflosc_protocol::Outside {
            all: those(uflosc_core::Outside::All),
            internet: those(uflosc_core::Outside::Internet),
        }
    }

    /// The machines the rules mean that a host has a way to, but does not run.
    fn elsewhere(&self, id: &str) -> Vec<Placed> {
        // By their ids, and whether they link themselves to this host.
        let mut there: BTreeMap<&str, bool> = BTreeMap::new();
        let entry = self.cloud.entry().map(|host| host.id.as_str());
        let roaming = |there: &mut BTreeMap<_, _>, here| {
            there.extend(self.cloud.roaming().map(|(vm, _)| (vm.id.as_str(), here)));
        };
        for host in self.cloud.peers(id).into_iter().flat_map(|peer| peer.reaches) {
            there.extend(self.on(&host.id).map(|vm| (vm.id.as_str(), false)));
            if entry == Some(host.id.as_str()) {
                roaming(&mut there, false);
            }
        }
        if entry == Some(id) {
            roaming(&mut there, true);
        }
        let placed = |(id, linked_here): (&str, bool)| {
            let vm = self.cloud.vms.get(id).filter(|vm| self.cloud.is_ruled(vm))?;
            Some(Placed { id: vm.id.clone(), name: vm.name.clone(), networks: self.attached(vm), linked_here })
        };
        let machines = there.into_iter().filter_map(placed);
        machines.chain(self.placed_devices(id)).collect()
    }

    /// Whether a host enforces the rules as they are now; none: it cannot.
    pub fn ruled(&self, host: &str) -> Option<bool> {
        let revision = self.rules_for(host)?.revision();
        Some(self.hosts.get(host).is_some_and(|presence| presence.facts.rules.as_ref() == Some(&revision)))
    }

    /// Takes a report of the agent on a host and answers with the machines that should be there.
    pub fn report_host(&mut self, envelope: &Envelope) -> Result<Envelope> {
        let asked: HostReport = envelope.peek()?;
        if self.cloud.host_agents.get(&asked.host) != Some(&envelope.key) {
            return Err(AppError::Refused("not the agent of a host of this cloud (any more) – join again"));
        }
        let (report, _) = envelope.open::<HostReport>(HOST)?;
        if !report.is_short() {
            return Err(ProtocolError::Format.into());
        }
        let now = now_ms();
        if report.time_ms.abs_diff(now) > CLOCK_SKEW_MS {
            return Err(AppError::Refused("the host's clock is more than five minutes off"));
        }
        if self.hosts.get(&report.host).is_some_and(|before| before.reported_ms >= report.time_ms) {
            return Err(AppError::Refused("a report from before the last one"));
        }
        let HostReport {
            host,
            time_ms,
            mut facts,
            machines,
            receiving,
            serials,
            copies,
            here,
            seen,
            tried,
            told,
            consoles,
            challenge,
        } = report;
        if let Some(key) = &facts.link_key
            && let Err(error) = self.take_link_key(&host, key)
        {
            facts.problem = facts.problem.or(Some(error.to_string()));
        }
        // First: what it says of itself is what its orders are made for.
        let (seen_ms, reported_ms) = (now, time_ms);
        let presence = HostPresence {
            seen_ms,
            facts,
            machines,
            receiving,
            serials,
            copies,
            here,
            seen,
            tried,
            told,
            consoles,
            challenge,
            reported_ms,
        };
        self.look_for_missing(now);
        let wrong = |presence: &HostPresence| {
            let copies = presence.copies.iter().flatten();
            let zone = |id: &str| self.cloud.copies.get(id).map(|copy| copy.zone.clone());
            let copies = copies.filter_map(|copy| Some((zone(&copy.id)?, copy.problem.clone()?)));
            let copies = copies.map(|(zone, problem)| ((EventAbout::Zone, zone), problem));
            let name = |id: &str| self.cloud.announcements.get(id).map(|one| one.name.clone());
            let told = presence.told.iter().filter_map(|told| Some((name(&told.id)?, told.problem.clone()?)));
            let told = told.map(|(name, problem)| ((EventAbout::Announcement, name), problem));
            events::problems(&host, &presence.facts, &presence.machines, copies.chain(told))
        };
        let before = self.hosts.get(&host);
        self.events.heard(now, Some(&host), (EventAbout::Host, host.clone()), before.is_none());
        self.events.compare(now, Some(&host), &before.map(wrong).unwrap_or_default(), &wrong(&presence));
        // Since the start of the management layer nobody said how they were before: that they are is nothing new.
        if let Some(before) = before {
            self.events.machines(now, &host, &before.machines, &presence.machines);
        }
        self.let_go(&host, presence.facts.problem.is_none());
        self.hosts.insert(host.clone(), presence);
        self.follow(now);
        let (machines_wanted, link) = (self.wanted(&host), self.link(&host));
        let orders = HostOrders {
            host: host.clone(),
            answers_ms: time_ms,
            machines: machines_wanted,
            link,
            rules: self.rules_for(&host),
        };
        Ok(Envelope::seal(&orders, self.keys()))
    }
}

mod announce;
mod console;
mod dynamic;
mod events;
mod foreign;
mod lookup;
mod place;
mod tsig;
mod vpn;
mod zones;

#[cfg(test)]
mod tests;
