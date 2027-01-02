// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the management layer of uflosc and its agents say to each other – no I/O.
//!
//! An agent joins with an [`Invite`], one line somebody copies into the machine's settings. The invite names the
//! cloud by the identity of its key, so the agent knows whom it talks to, even without TLS in between; its secret
//! never travels, only a proof made with it. From then on both sides sign every message ([`Envelope`]) with the
//! hybrid keys of `kernoid_crypt::pq`: the agent what it [`Report`]s, the cloud what it [`Orders`]. An agent asks, it
//! never listens. What is said is signed, not encrypted: over networks others can read, put TLS in front.

use kernoid_core::{Sha256Hash, base64url, from_base64url};
use kernoid_crypt::{
    Domain,
    pq::{HybridKeys, HybridVerifyingKey},
    secret,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// What the keys of an agent are for.
pub const AGENT: Domain = Domain { label: "uflosc/agent", scheme: "uflosc" };

/// What the keys of an agent on a host are for: another role than in a virtual machine.
pub const HOST: Domain = Domain { label: "uflosc/host", scheme: "uflosc" };

/// What the keys of a cloud are for: its journal and its answers to agents.
pub const CLOUD: Domain = Domain { label: "uflosc/cloud", scheme: "uflosc" };

/// How often an agent reports, in seconds.
pub const REPORT_EVERY_S: u64 = 30;

/// How often the agent on a host reports, in seconds: somebody waits for a machine to start.
pub const HOST_REPORT_EVERY_S: u64 = 10;

/// How far the clocks of an agent and its cloud may be apart, in milliseconds.
pub const CLOCK_SKEW_MS: u64 = 5 * 60 * 1000;

/// The path an agent joins at.
pub const JOIN_PATH: &str = "/api/v1/agent/join";

/// The path an agent reports at.
pub const REPORT_PATH: &str = "/api/v1/agent/report";

/// The path the agent on a host joins at.
pub const HOST_JOIN_PATH: &str = "/api/v1/host-agent/join";

/// The path the agent on a host reports at.
pub const HOST_REPORT_PATH: &str = "/api/v1/host-agent/report";

/// Where the agent on a host asks for the consoles somebody wants, and carries them.
pub const HOST_CONSOLE_PATH: &str = "/api/v1/host-agent/console";

/// The most recipes and the most machines a host reports.
pub const HOST_LIST_MAX: usize = 200;

/// Why a message is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// An invite that is not one, or not whole.
    #[error("not an invite of uflosc – copy the whole line")]
    Invite,
    /// A message that cannot be read.
    #[error("the message cannot be read")]
    Format,
    /// A signature that is not the sender's.
    #[error("the signature is not valid")]
    Signature,
    /// The cloud that answered is not the one of the invite.
    #[error("this is not the cloud the invite is for")]
    Cloud,
    /// No randomness from the system.
    #[error("the system gives no randomness")]
    Random,
}

/// The mark in front of an invite, so that people and programs recognise one.
const INVITE_MARK: &str = "uflosc-invite-1.";

/// What lets one machine join: where the cloud is, which one it is, and a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    /// Where agents reach the cloud, such as `http://192.168.1.10:18111`.
    pub url: String,
    /// Which invite it is.
    pub id: String,
    /// The secret, base64url.
    pub secret: String,
    /// The identity of the cloud's key.
    pub cloud: Sha256Hash,
    /// For a host that reaches the cloud through a link only: the link, to be made before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkOrders>,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite").field("url", &self.url).field("id", &self.id).finish_non_exhaustive()
    }
}

impl Invite {
    /// The invite as one line.
    pub fn encode(&self) -> String {
        format!("{INVITE_MARK}{}", base64url(&serde_json::to_vec(self).expect("an invite is JSON")))
    }

    /// Reads the line.
    pub fn decode(line: &str) -> Result<Self, ProtocolError> {
        let data = line.trim().strip_prefix(INVITE_MARK).and_then(from_base64url).ok_or(ProtocolError::Invite)?;
        serde_json::from_slice(&data).map_err(|_| ProtocolError::Invite)
    }
}

/// What an agent sees of the machine it runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Facts {
    /// The name of the machine where it runs – the one omaflake gave it.
    pub vm: Option<String>,
    /// The computer it runs on, as omaflake says.
    pub host: Option<String>,
    /// Its own host name.
    pub hostname: String,
    /// The operating system with its version.
    pub system: String,
    /// The architecture, as Rust names it.
    pub arch: String,
    /// The address it reaches the cloud from.
    pub address: Option<String>,
    /// The version of the agent.
    pub agent: String,
}

impl Facts {
    /// What the machine is called: by omaflake, else by itself.
    pub fn name(&self) -> &str {
        self.vm.as_deref().unwrap_or(&self.hostname)
    }

    /// Whether no text is longer than it should be: it comes from a machine, and is kept and shown.
    pub fn is_short(&self) -> bool {
        let some = [&self.vm, &self.host, &self.address].into_iter().flatten();
        let mut all = some.chain([&self.hostname, &self.system, &self.arch, &self.agent]);
        all.all(|text| text.len() <= 255 && !text.chars().any(char::is_control))
    }
}

/// An agent asks to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    /// The invite's id.
    pub invite: String,
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// The machine.
    pub facts: Facts,
}

/// The cloud lets an agent in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The guest's id from now on.
    pub guest: String,
    /// The [`Join::time_ms`] this answers.
    pub answers_ms: u64,
}

/// An agent says how things are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The guest.
    pub guest: String,
    /// When, in milliseconds since 1970; later than the one before.
    pub time_ms: u64,
    /// The machine.
    pub facts: Facts,
    /// The settings it has applied, by [`Settings::revision`].
    pub applied: Option<Sha256Hash>,
    /// Why the settings could not be applied.
    pub problem: Option<String>,
    /// The public key of the machine's own link; none: it cannot have one.
    #[serde(default)]
    pub link_key: Option<String>,
}

/// The way of a machine into its networks when no hypervisor has it there: a link of its own to one host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineLink {
    /// The public key of that host.
    pub key: String,
    /// Where it is reached.
    pub endpoint: String,
    /// Its networks.
    pub networks: Vec<MachineNetwork>,
    /// The hosts that pass on requests for its web addresses.
    pub gateways: Vec<std::net::Ipv4Addr>,
}

/// A network a machine is in, or after those one with machines that a rule lets it talk to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineNetwork {
    /// What it is called.
    pub name: String,
    /// The machine's address there; if it is not in this network, that in its first.
    pub address: std::net::Ipv4Addr,
    /// The other machines there; if it is not in this network, those it may reach or that may reach it.
    pub others: Vec<Neighbour>,
}

/// Another machine in a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Neighbour {
    /// What it is called.
    pub name: String,
    /// Its address.
    pub address: std::net::Ipv4Addr,
}

/// What the cloud wants a machine to be like. Deliberately a list of things an agent knows how to do, never commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The SSH public keys let in, besides those the machine has already.
    pub ssh_keys: Vec<String>,
    /// The machine's own link; none: it needs none, or cannot have one. Left out then, so that agents from before
    /// come to the same [`Settings::revision`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<MachineLink>,
}

impl Settings {
    /// Which settings these are.
    pub fn revision(&self) -> Sha256Hash {
        Sha256Hash::of(&serde_json::to_vec(self).expect("settings are JSON"))
    }
}

/// The cloud's answer to a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    /// The guest they are for.
    pub guest: String,
    /// The [`Report::time_ms`] this answers.
    pub answers_ms: u64,
    /// How the machine should be; none: it does not belong to a machine of the cloud yet.
    pub settings: Option<Settings>,
}

/// Whether a text of an agent may be kept and shown.
fn fits(text: &str, most: usize) -> bool {
    text.len() <= most && !text.chars().any(char::is_control)
}

/// Something a host can make machines from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Recipe {
    /// What it is asked for by, such as `omaflake.nixos.neovim-minimal`.
    pub id: String,
    /// The system it makes: `nixos` or `macos`.
    pub system: String,
    /// Whether there is an image already: without one the first start builds it, which takes a while.
    pub built: bool,
}

/// What the agent on a host sees of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct HostFacts {
    /// The host itself; `vm` and `host` are empty.
    pub machine: Facts,
    /// What runs its machines, with the version; none: it cannot be reached.
    pub driver: Option<String>,
    /// Why not.
    pub problem: Option<String>,
    /// What machines can be made from here.
    pub recipes: Vec<Recipe>,
    /// The public key of its link to other hosts; none: it has none. Agents from before do not say it.
    #[serde(default)]
    pub link_key: Option<String>,
    /// The web addresses it takes requests for and has no certificate for.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub ways: Vec<WayProblem>,
    /// The certificates it has for the web addresses it takes requests for. Agents from before do not say them.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub certificates: Vec<Certificate>,
    /// The ports of the plan it cannot listen at.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub ports: Vec<PortProblem>,
    /// The [`Rules::revision`] of the rules in force; none: it enforces none. Agents from before do not say it.
    #[serde(default)]
    pub rules: Option<String>,
    /// The zones of DNS it answers for with signatures. Agents from before do not say it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub zones: Vec<String>,
    /// Whether machines can leave through another host here, and those of others through this one. Agents from before cannot.
    #[serde(default)]
    pub lets_out: bool,
    /// Whether devices of people can link themselves to this host, and get no further than they may. Agents from before would
    /// trust them like a host, so they are told of none.
    #[serde(default)]
    pub takes_devices: bool,
    /// How many processors it has. Agents from before do not say it, nor the next two.
    #[serde(default)]
    pub cpus: Option<u32>,
    /// Its memory, in MiB.
    #[serde(default)]
    pub memory_mib: Option<u64>,
    /// How much is free where the disks of its machines are, in GiB. They grow as they are filled.
    #[serde(default)]
    pub disk_free_gib: Option<u64>,
}

/// How a machine is where it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// The agent is making, starting or stopping it.
    Working,
    /// It runs.
    Running,
    /// It is there and off.
    Stopped,
    /// It was never made, or somebody removed it.
    Missing,
}

/// How the building of an image goes. A build that hangs looks like a slow one; how long it has been quiet tells more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Build {
    /// For how many seconds nothing new came from it, by the host's clock.
    pub quiet_s: u64,
    /// The packages done in this step.
    pub packages_done: u64,
    /// The packages announced for this step; 0: none were.
    pub packages: u64,
    /// The newest line of its log.
    pub last_line: Option<String>,
}

/// A machine an agent made, or was asked to make. Machines of others on the same host are not reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Machine {
    /// Its id in the cloud.
    pub id: String,
    /// What it is called on the host.
    pub name: String,
    /// How it is.
    pub phase: Phase,
    /// The last wish the agent took up: the time it was asked.
    pub answered: u64,
    /// What the agent is doing with it.
    pub doing: Option<String>,
    /// The build of its image, while that goes on. Agents from before do not say it.
    #[serde(default)]
    pub build: Option<Build>,
    /// Why the last wish did not come true.
    pub problem: Option<String>,
    /// Whether its console can be opened now. Agents from before do not say it, and cannot.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub console: bool,
}

/// The agent on a host asks to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostJoin {
    /// The invite's id.
    pub invite: String,
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
}

/// The cloud lets the agent on a host in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostWelcome {
    /// The host it is.
    pub host: String,
    /// The [`HostJoin::time_ms`] this answers.
    pub answers_ms: u64,
}

/// The agent on a host says how things are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostReport {
    /// The host.
    pub host: String,
    /// When, in milliseconds since 1970; later than the one before.
    pub time_ms: u64,
    /// The host.
    pub facts: HostFacts,
    /// The machines the agent made.
    pub machines: Vec<Machine>,
    /// The key secrets for this host are sealed to, base64url; none: it has no place for any. Agents from before do not
    /// say it, nor the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiving: Option<String>,
    /// The serial number of every zone it answers for, by name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub serials: std::collections::BTreeMap<String, u32>,
    /// How it is doing with the zones it fetches from elsewhere; none: an agent from before, which cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<Vec<CopyState>>,
    /// Where it is, if it was asked to say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub here: Option<Here>,
    /// From where the hosts talk to it that it was asked to watch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<Seen>,
    /// What came of [`LinkOrders::tries`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<Tried>,
    /// How it goes with [`LinkOrders::announcements`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<Told>,
    /// The key the consoles of its machines are sealed to, base64url; none: this agent cannot open any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consoles: Option<String>,
    /// What [`Designer::name`] has to say in DNS, as the text at `_acme-challenge` below it, for whoever makes its certificate.
    /// Only while it is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<String>,
}

/// What a provider elsewhere knows of this host's address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// Which one: [`Announcement::id`].
    pub id: String,
    /// The addresses it took last.
    pub addresses: Vec<std::net::IpAddr>,
    /// When, in milliseconds since 1970.
    pub told_ms: Option<u64>,
    /// Why it did not take the newest ones.
    pub problem: Option<String>,
    /// It is not told any more until somebody changes something.
    pub stopped: bool,
}

/// Where a host is, by itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Here {
    /// The addresses it talks to the internet with: at most one of IPv4 and one of IPv6.
    pub card: Vec<std::net::IpAddr>,
    /// What the service elsewhere answered, if there is one to ask.
    pub asked: Option<std::net::IpAddr>,
    /// Why that did not answer.
    pub problem: Option<String>,
}

/// From where another host talks to this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The public key of its link.
    pub key: String,
    /// The address.
    pub address: std::net::IpAddr,
    /// Since when it is this one, in milliseconds since 1970.
    pub since_ms: u64,
    /// When the two last agreed on a key.
    pub heard_ms: u64,
}

/// Whether somebody answers at a place, for TCP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    /// The place.
    pub at: std::net::SocketAddr,
    /// Whether a connection came about.
    pub open: bool,
}

impl HostReport {
    /// Whether nothing is longer than it should be.
    pub fn is_short(&self) -> bool {
        let some = |text: &Option<String>, most| text.as_ref().is_none_or(|text| fits(text, most));
        let facts = &self.facts;
        facts.machine.is_short()
            && some(&facts.driver, 255)
            && some(&facts.problem, 1000)
            && some(&facts.link_key, 44)
            && some(&facts.rules, 100)
            && facts.ways.iter().all(|way| fits(&way.name, 253) && fits(&way.problem, 1000))
            && facts.certificates.iter().all(|one| fits(&one.name, 253) && fits(&one.issuer, 255))
            && facts.zones.len() <= HOST_LIST_MAX
            && facts.zones.iter().all(|zone| fits(zone, 253))
            && some(&self.receiving, 4096)
            && some(&self.consoles, 4096)
            && some(&self.challenge, 100)
            && self.serials.len() <= HOST_LIST_MAX
            && self.serials.keys().all(|zone| fits(zone, 253))
            && self.copies.as_ref().is_none_or(|copies| {
                let short = |copy: &CopyState| fits(&copy.id, 100) && some(&copy.problem, 255);
                copies.len() <= HOST_LIST_MAX && copies.iter().all(short)
            })
            && self.here.as_ref().is_none_or(|here| here.card.len() <= 2 && some(&here.problem, 255))
            && self.seen.len() <= HOST_LIST_MAX
            && self.seen.iter().all(|seen| fits(&seen.key, 44))
            && self.tried.len() <= HOST_LIST_MAX
            && self.told.len() <= HOST_LIST_MAX
            && self.told.iter().all(|told| fits(&told.id, 100) && told.addresses.len() <= 2 && some(&told.problem, 255))
            && facts.recipes.len() <= HOST_LIST_MAX
            && facts.recipes.iter().all(|recipe| fits(&recipe.id, 200) && fits(&recipe.system, 20))
            && self.machines.len() <= HOST_LIST_MAX
            && self.machines.iter().all(|machine| {
                fits(&machine.id, 100)
                    && fits(&machine.name, 255)
                    && some(&machine.doing, 255)
                    && machine.build.as_ref().is_none_or(|build| some(&build.last_line, 255))
                    && some(&machine.problem, 1000)
            })
    }
}

/// A network a machine should be in, and its place there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    /// The network's id in the cloud.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its addresses, such as `10.10.0.0/24`.
    pub cidr: String,
    /// The machine's address there.
    pub address: std::net::Ipv4Addr,
}

/// Another host to talk to, with WireGuard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// Its public key.
    pub key: String,
    /// Where it is; none: it comes by itself.
    pub endpoint: Option<String>,
    /// What is reached there: hosts, and machines on them.
    pub addresses: Vec<std::net::Ipv4Addr>,
}

/// A machine on another host, in a network of this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elsewhere {
    /// The network's id in the cloud.
    pub network: String,
    /// The machine's name.
    pub name: String,
    /// Its address there.
    pub address: std::net::Ipv4Addr,
}

/// How a host is linked to the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOrders {
    /// Its own address among the hosts.
    pub address: std::net::Ipv4Addr,
    /// Whom it talks to.
    pub peers: Vec<Peer>,
    /// The machines it reaches there that share a network with one of its own.
    pub elsewhere: Vec<Elsewhere>,
    /// The web addresses this host takes requests for.
    #[serde(default)]
    pub ways: Vec<Way>,
    /// The names it sends on to a web address elsewhere. Agents from before do not know of them, and nobody answers there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<Redirect>,
    /// Who may reach machines of this host from outside, because of such an address on another one.
    #[serde(default)]
    pub doors: Vec<Door>,
    /// The ports of this host that lead to machines.
    #[serde(default)]
    pub ports: Vec<Port>,
    /// The zones of DNS this host answers for.
    #[serde(default)]
    pub zones: Vec<Zone>,
    /// The zones of DNS it fetches from elsewhere and answers for as they are. Agents from before do not know of them, and
    /// go on with the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<Copied>,
    /// Where devices elsewhere report their address: a web address of this host, of which it passes on [`UPDATES_PATH`] and
    /// nothing else. Agents from before do not know of it, and nobody answers there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<Way>,
    /// Its address changes: it is to say where it is. Agents from before do not know of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changing: Option<Changing>,
    /// The keys of the hosts whose address changes: it is to say from where they talk to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watched: Vec<String>,
    /// Where it is to try whether others get in, now and then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tries: Vec<std::net::SocketAddr>,
    /// Whom it is to tell elsewhere where it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub announcements: Vec<Announcement>,
    /// The addresses of the machines that link themselves to this host. Unlike a host they are not trusted: they get
    /// into their networks and nowhere else.
    #[serde(default)]
    pub roaming: Vec<std::net::Ipv4Addr>,
    /// The networks those machines are in, such as `10.10.0.0/24`.
    #[serde(default)]
    pub networks: Vec<String>,
    /// The machines of this host that leave for the internet through another one. Agents from before do not know of it, and
    /// let them out here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaving: Option<Leaving>,
    /// The machines of other hosts that leave through this one. Agents from before do not know of it, and let nothing out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub let_out: Vec<std::net::Ipv4Addr>,
    /// What the devices of people that link themselves to this host find here. Only for an agent that says it keeps them to
    /// that ([`HostFacts::takes_devices`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Devices>,
    /// The designer, for those devices: on the host the management layer runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designer: Option<Designer>,
}

/// What devices that link themselves to a host find there. They are peers of its link like others, and not trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    /// Where they ask for names.
    pub names: std::net::Ipv4Addr,
    /// The zone with the name of the designer, as they see it: signed like the one for everybody, with one address more.
    pub zone: Zone,
}

/// The management layer, as devices reach it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Designer {
    /// The domain name. Its certificate comes over DNS: nobody outside reaches it.
    pub name: String,
    /// The address this host has for it in its link.
    pub address: std::net::Ipv4Addr,
    /// Where the management layer listens on this host.
    pub to: std::net::SocketAddr,
}

/// The way out of a host through another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaving {
    /// The key of that host, one of the peers; none: nobody knows it yet, and nothing gets out.
    pub through: Option<String>,
    /// The machines, by their addresses.
    pub machines: Vec<std::net::Ipv4Addr>,
}

/// A name at a provider elsewhere that is to lead to a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    /// Which one.
    pub id: String,
    /// Another one whenever somebody changed something of it.
    pub revision: String,
    /// The whole domain name.
    pub name: String,
    /// Where the cloud found the host last, for one that cannot see it itself.
    pub addresses: Vec<std::net::IpAddr>,
    /// Who is told, and how.
    pub to: Announced,
}

/// How a provider is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Announced {
    /// Over the web (dyndns2).
    Web {
        /// Where.
        url: String,
        /// The user name there.
        user: String,
        /// The password, sealed to the host like a key.
        password: SealedKey,
    },
    /// By an update of DNS (RFC 2136).
    Dns {
        /// The name server.
        server: String,
        /// The zone.
        zone: String,
        /// The key.
        key: SealedKey,
    },
}

/// How a host finds out where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changing {
    /// A service elsewhere that answers with the address a question came from; none: nobody is asked.
    pub asks: Option<String>,
}

/// Where devices report their address, as every provider of changing addresses has it, and the port of the management layer
/// that knows this path only.
pub const UPDATES_PATH: &str = "/nic/update";
/// See [`UPDATES_PATH`].
pub const UPDATES_PORT: u16 = 18112;

/// A zone of DNS. Every host that answers for it gets the same, but for `address`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    /// The domain name.
    pub name: String,
    /// The address of IPv4 the host that answers is reached at. With `records`, what agents from before `signed` go by.
    pub address: std::net::Ipv4Addr,
    /// The address of IPv6 that host answers at, too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// Where the web addresses in it lead.
    pub records: Vec<Record>,
    /// Everything in it, signed with DNSSEC; nothing else is answered then. None: from a cloud from before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed: Vec<Signed>,
    /// Who may fetch it as a whole. Agents from before do not know of it, and let nobody.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transfers: Vec<Transfer>,
}

/// A name server elsewhere that may fetch a zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    /// From where; with a key there may be none: from everywhere.
    pub addresses: Vec<std::net::IpAddr>,
    /// Whom to tell when the zone is new.
    pub notify: Vec<std::net::IpAddr>,
    /// The keys it shows itself with, any one of them. None: its address is enough.
    pub keys: Vec<SealedKey>,
}

/// A zone that is managed elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    /// Which one: another one of the same name is fetched anew.
    pub id: String,
    /// The domain name.
    pub zone: String,
    /// The address of IPv6 this host answers at, too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// Who has it. They alone may say that it is new.
    pub from: Vec<std::net::IpAddr>,
    /// What this host shows itself with, and they too. None: their addresses are enough.
    pub keys: Vec<SealedKey>,
}

/// How a host is doing with a zone that is managed elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyState {
    /// Which one: [`Copied::id`].
    pub id: String,
    /// The serial number of what it answers with; none: it has not got the zone yet.
    pub serial: Option<u32>,
    /// When it last heard from where it is managed that this is the newest, in milliseconds since 1970.
    pub checked_ms: Option<u64>,
    /// Nobody confirmed it for too long: it does not answer for it any more.
    pub expired: bool,
    /// Why the last attempt failed; none: it did not.
    pub problem: Option<String>,
}

/// A key of TSIG for one host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedKey {
    /// Its name.
    pub name: String,
    /// `hmac-sha256`, `hmac-sha384` or `hmac-sha512`.
    pub algorithm: String,
    /// The secret, sealed to [`HostReport::receiving`] with [`key_context`], base64url.
    pub sealed: String,
}

/// What the secret of a key is sealed with: it opens as no other key.
pub fn key_context(name: &str, algorithm: &str) -> Vec<u8> {
    format!("uflosc tsig\0{name}\0{algorithm}").into_bytes()
}

/// What the key of a console is sealed with: it opens for this session at this machine only.
pub fn console_context(session: &str, vm: &str) -> Vec<u8> {
    format!("uflosc console\0{session}\0{vm}").into_bytes()
}

/// What a piece of a console is sealed with: it counts at its place only, and in its direction.
pub fn piece_context(session: &str, direction: Direction, at: u64) -> Vec<u8> {
    let direction = match direction {
        Direction::In => "in",
        Direction::Out => "out",
    };
    format!("uflosc console piece\0{session}\0{direction}\0{at}").into_bytes()
}

/// Which way a piece of a console goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// What somebody types.
    In,
    /// What the machine writes.
    Out,
}

/// How long the cloud keeps a question of [`ConsoleAsk`] open when there is nothing to say. Shorter than an agent waits for
/// an answer.
pub const CONSOLE_WAIT_S: u64 = 15;

/// How much a piece of a console has at most, in bytes.
pub const CONSOLE_PIECE_MAX: usize = 32 * 1024;

/// The agent on a host about the consoles of its machines. What is typed and written is sealed with the key of the
/// session: agents may reach the cloud without TLS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleAsk {
    /// The host.
    pub host: String,
    /// Something nobody can guess: the answer repeats it.
    pub ask: String,
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// What it is about.
    pub about: ConsoleAbout,
}

/// What an agent asks about consoles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleAbout {
    /// Which sessions are to be opened, besides the ones it has. Answered when there is one, or after a while.
    Wait {
        /// The sessions it has.
        known: Vec<String>,
    },
    /// What the machine wrote.
    Output {
        /// The session.
        session: String,
        /// The number of this piece, from 0 on.
        at: u64,
        /// The piece, sealed, base64url.
        data: String,
    },
    /// What was typed. Answered when there is something, or after a while.
    Input {
        /// The session.
        session: String,
        /// The number of the next piece: the ones before have arrived.
        next: u64,
    },
    /// The session is over at the host.
    End {
        /// The session.
        session: String,
        /// Whether the machine has gone off; else its console could not be opened or read.
        off: bool,
    },
}

impl ConsoleAsk {
    /// Whether nothing is longer than it should be.
    pub fn is_short(&self) -> bool {
        fits(&self.ask, 100)
            && match &self.about {
                ConsoleAbout::Wait { known } => known.len() <= 100 && known.iter().all(|one| fits(one, 100)),
                ConsoleAbout::Output { session, data, .. } => fits(session, 100) && data.len() <= 2 * CONSOLE_PIECE_MAX,
                ConsoleAbout::Input { session, .. } | ConsoleAbout::End { session, .. } => fits(session, 100),
            }
    }
}

/// The cloud answers an agent about consoles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleAnswer {
    /// The [`ConsoleAsk::ask`] this answers.
    pub ask: String,
    /// The sessions to open.
    pub open: Vec<ConsoleOpen>,
    /// What was typed, sealed, base64url, from the number on that was asked for.
    pub input: Vec<String>,
    /// Whether the session is over.
    pub over: bool,
}

/// A session with the console of a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleOpen {
    /// The session.
    pub session: String,
    /// The machine, by its id in the cloud.
    pub vm: String,
    /// The key of the session, sealed to [`HostReport::consoles`], base64url.
    pub key: String,
}

/// One finished record of a zone. The host does not need to understand it, and cannot change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    /// The whole domain name; its first label may be `*`.
    pub name: String,
    /// How long others may remember it, in seconds.
    pub ttl: u32,
    /// The number of its type.
    pub kind: u16,
    /// What it says as it goes over the wire, base64url.
    pub data: String,
}

/// Where a name in a zone leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The whole domain name.
    pub name: String,
    /// The address.
    pub address: std::net::IpAddr,
}

/// How a web address is doing on the host that takes its requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct WayProblem {
    /// The domain name.
    pub name: String,
    /// Why there is no certificate for it, or no new one.
    pub problem: String,
    /// When that was, in milliseconds since 1970. Agents from before do not say it.
    #[serde(default)]
    pub time_ms: Option<u64>,
}

/// The certificate a host shows for a web address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Certificate {
    /// The domain name.
    pub name: String,
    /// Who made it.
    #[cfg_attr(feature = "schema", schema(example = "Let's Encrypt"))]
    pub issuer: String,
    /// From when it is good, in milliseconds since 1970.
    pub not_before_ms: u64,
    /// Until when.
    pub not_after_ms: u64,
}

/// A port of the plan a host cannot listen at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct PortProblem {
    /// The port of the host.
    pub port: u16,
    /// Why not.
    pub problem: String,
}

/// A port of a host and where its connections go, for TCP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    /// The port the host listens at, for everybody.
    pub outside: u16,
    /// The machine's address.
    pub address: std::net::Ipv4Addr,
    /// The port the machine listens at.
    pub inside: u16,
    /// Whether the machine hears first who connects, with the PROXY protocol.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proxy: bool,
}

/// A web address and where its requests go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    /// The domain name.
    pub name: String,
    /// The machine's address.
    pub address: std::net::Ipv4Addr,
    /// The port it listens at, for HTTP.
    pub port: u16,
}

/// Names that lead to a web address elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redirect {
    /// The domain names.
    pub names: Vec<String>,
    /// The web address.
    pub target: String,
    /// Whether the path and the query go along, behind it.
    pub path: bool,
    /// Whether browsers may remember it.
    pub permanent: bool,
}

/// One host that may reach one port of a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    /// The host's address among the hosts.
    pub from: std::net::Ipv4Addr,
    /// The machine's address.
    pub to: std::net::Ipv4Addr,
    /// The port, for TCP.
    pub port: u16,
}

/// A machine a host should have, and whether it was asked to run. Like [`Settings`], it says what should be; how to get
/// there only the agent knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// Its id in the cloud.
    pub id: String,
    /// What to call it.
    pub name: String,
    /// What to make it from.
    pub recipe: String,
    /// The system it is: `nixos` or `macos`.
    pub system: String,
    /// Processors.
    pub cpus: u32,
    /// Memory in MiB.
    pub memory_mib: u64,
    /// Disk in GiB.
    pub disk_gib: u64,
    /// The SSH public keys let in from the first start on. Only the hypervisor can hand them over; with omaflake the
    /// agent in the machine brings them. Clouds from before do not say them.
    #[serde(default)]
    pub ssh_keys: Vec<String>,
    /// Its networks; it reaches the outside through the first. Only the hypervisor builds them. Clouds from before do
    /// not say them.
    #[serde(default)]
    pub networks: Vec<Attached>,
    /// On or off.
    pub on: bool,
    /// When that was asked. The agent takes up every wish once.
    pub asked: u64,
}

/// One end of what a rule allows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Side {
    /// The machines that have this network as their first, by its id in the cloud.
    Network { id: String },
    /// A machine, by its id in the cloud.
    Machine { id: String },
}

/// What a rule lets through; ports from the first to the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Service {
    /// TCP to these ports.
    Tcp { from: u16, to: u16 },
    /// UDP to these ports.
    Udp { from: u16, to: u16 },
    /// Asking whether somebody is there.
    Ping,
    /// Everything.
    All,
}

/// Something the cloud's rules allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    /// Who begins.
    pub from: Side,
    /// Who is reached.
    pub to: Side,
    /// With what.
    pub services: Vec<Service>,
}

/// Who may reach whom, for a host that can enforce it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    /// The networks whose machines all reach each other, by their ids in the cloud. One that is missing here is closed.
    pub open: Vec<String>,
    /// What is allowed besides.
    pub allowed: Vec<Allowed>,
    /// The machines the rules mean that are not on this host and that it has a way to, as the plan has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<Placed>,
    /// What is let out of the cloud, for a hypervisor; none: everything. Clouds from before do not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<Outside>,
}

/// Which networks let their machines out of the cloud, by their ids there. One that is missing here lets nothing out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outside {
    /// Everywhere.
    pub all: Vec<String>,
    /// To addresses of the internet, not to private ones.
    pub internet: Vec<String>,
}

/// A machine that is not on the host this is told to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// Its id in the cloud.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its networks; towards others, the first counts.
    pub networks: Vec<Attached>,
    /// Whether it links itself to this host. Then this one asks the rules for it whomever it talks to: nobody does so
    /// where it runs.
    pub linked_here: bool,
}

impl Rules {
    /// Which rules these are, for [`HostFacts::rules`].
    pub fn revision(&self) -> String {
        Sha256Hash::of(&serde_json::to_vec(self).expect("rules are JSON")).to_string()
    }
}

/// The cloud's answer to a host's report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostOrders {
    /// The host they are for.
    pub host: String,
    /// The [`HostReport::time_ms`] this answers.
    pub answers_ms: u64,
    /// Every machine that was ever asked to run here. One the agent made that is missing here is stopped, never removed.
    pub machines: Vec<Wanted>,
    /// Its link to the other hosts; none: leave it as it is. Clouds from before do not say it.
    #[serde(default)]
    pub link: Option<LinkOrders>,
    /// The rules of the cloud, for a hypervisor; none: leave it as it is. Clouds from before do not say it.
    #[serde(default)]
    pub rules: Option<Rules>,
}

/// A kind of message; its name is signed with it, so that one is never taken for another.
pub trait Message: Serialize + DeserializeOwned {
    /// The name.
    const NAME: &'static str;
}

impl Message for Join {
    const NAME: &'static str = "join";
}
impl Message for Welcome {
    const NAME: &'static str = "welcome";
}
impl Message for Report {
    const NAME: &'static str = "report";
}
impl Message for Orders {
    const NAME: &'static str = "orders";
}

impl Message for HostJoin {
    const NAME: &'static str = "host-join";
}
impl Message for HostWelcome {
    const NAME: &'static str = "host-welcome";
}
impl Message for HostReport {
    const NAME: &'static str = "host-report";
}
impl Message for HostOrders {
    const NAME: &'static str = "host-orders";
}
impl Message for ConsoleAsk {
    const NAME: &'static str = "host-console";
}
impl Message for ConsoleAnswer {
    const NAME: &'static str = "host-console-answer";
}

/// A signed message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// The message as JSON – signed as it is written here.
    pub body: String,
    /// The sender's verifying key, base64url.
    pub key: String,
    /// The hybrid signature, base64url.
    pub signature: String,
    /// With a [`Join`] or [`HostJoin`]: the proof that the sender has the invite's secret, base64url.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
}

fn signed_text(name: &str, body: &str) -> Vec<u8> {
    format!("uflosc {name} v1\0{body}").into_bytes()
}

/// What the proof of an invite covers: the message and the key that joins.
fn proven_text(body: &str, key: &str) -> Vec<u8> {
    format!("uflosc invite v1\0{key}\0{body}").into_bytes()
}

/// A verifying key as text.
pub fn key_text(key: &HybridVerifyingKey) -> String {
    base64url(&key.0)
}

impl Envelope {
    /// Signs a message.
    pub fn seal<M: Message>(message: &M, keys: &HybridKeys) -> Self {
        let body = serde_json::to_string(message).expect("a message is JSON");
        let signature = base64url(&keys.sign(&signed_text(M::NAME, &body)));
        Envelope { body, key: key_text(keys.verifying()), signature, proof: None }
    }

    /// Adds the proof that the sender has the secret of an invite.
    pub fn with_proof(mut self, secret: &str) -> Self {
        self.proof = Some(base64url(&secret::keyed(secret.as_bytes(), &proven_text(&self.body, &self.key))));
        self
    }

    /// Whether the sender has the secret of an invite.
    pub fn proves(&self, secret: &str) -> bool {
        let proof = self.proof.as_deref().and_then(from_base64url).unwrap_or_default();
        secret::eq(&proof, &secret::keyed(secret.as_bytes(), &proven_text(&self.body, &self.key)))
    }

    /// Reads the message without believing it: who is meant to have signed it may stand in it.
    pub fn peek<M: Message>(&self) -> Result<M, ProtocolError> {
        serde_json::from_str(&self.body).map_err(|_| ProtocolError::Format)
    }

    /// The message, if the key in the envelope signed it. Whose key that is, the caller has to know.
    pub fn open<M: Message>(&self, domain: Domain) -> Result<(M, HybridVerifyingKey), ProtocolError> {
        let key = HybridVerifyingKey(from_base64url(&self.key).ok_or(ProtocolError::Format)?);
        let signature = from_base64url(&self.signature).ok_or(ProtocolError::Format)?;
        if !key.verify(domain, &signed_text(M::NAME, &self.body), &signature) {
            return Err(ProtocolError::Signature);
        }
        Ok((self.peek()?, key))
    }
}

/// A new secret of an invite.
pub fn new_secret() -> Result<String, ProtocolError> {
    secret::token().map_err(|_| ProtocolError::Random)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join() -> Join {
        Join { invite: "i".into(), time_ms: 1, facts: Facts::default() }
    }

    #[test]
    fn an_invite_is_one_line() {
        let cloud = Sha256Hash::of(b"key");
        let invite =
            Invite { url: "http://10.0.0.1:1".into(), id: "i".into(), secret: "s3cret".into(), cloud, link: None };
        let line = invite.encode();
        assert_eq!(Invite::decode(&format!(" {line}\n")).unwrap(), invite);
        assert_eq!(Invite::decode(&line[..line.len() - 5]), Err(ProtocolError::Invite));
        assert!(!format!("{invite:?}").contains("s3cret"));
    }

    #[test]
    fn a_host_says_how_a_build_goes_or_not() {
        // As an agent from before builds were reported writes it.
        let old = r#"{"id":"1","name":"web","phase":"working","answered":1,"doing":"starting","problem":null}"#;
        let mut machine: Machine = serde_json::from_str(old).unwrap();
        assert_eq!(machine.build, None);
        let mut short = |line: &str| {
            machine.build = Some(Build { last_line: Some(line.into()), ..Build::default() });
            let machines = vec![machine.clone()];
            HostReport {
                host: "h".into(),
                time_ms: 1,
                facts: HostFacts::default(),
                machines,
                receiving: None,
                serials: Default::default(),
                copies: None,
                here: None,
                seen: vec![],
                tried: vec![],
                told: vec![],
                consoles: None,
                challenge: None,
            }
            .is_short()
        };
        assert!(short("building"));
        assert!(!short(&"x".repeat(256)) && !short("two\nlines"));
    }

    #[test]
    fn a_changed_message_is_refused() {
        let keys = HybridKeys::generate(AGENT);
        let envelope = Envelope::seal(&join(), &keys);
        let (read, key) = envelope.open::<Join>(AGENT).unwrap();
        assert_eq!((read, &key), (join(), keys.verifying()));
        let changed = Envelope { body: envelope.body.replace("\"i\"", "\"j\""), ..envelope.clone() };
        assert_eq!(changed.open::<Join>(AGENT).unwrap_err(), ProtocolError::Signature);
        // Not in another role, not as another message.
        assert!(envelope.open::<Join>(CLOUD).is_err());
        assert_eq!(envelope.open::<Report>(AGENT).unwrap_err(), ProtocolError::Signature);
    }

    #[test]
    fn a_proof_holds_for_one_key_and_message() {
        let (mine, other) = (HybridKeys::generate(AGENT), HybridKeys::generate(AGENT));
        let envelope = Envelope::seal(&join(), &mine).with_proof("secret");
        assert!(envelope.proves("secret"));
        assert!(!envelope.proves("other"));
        assert!(!Envelope::seal(&join(), &mine).proves("secret"));
        // Somebody in between signs the same message with a key of their own.
        let stolen = Envelope { proof: envelope.proof, ..Envelope::seal(&join(), &other) };
        assert!(!stolen.proves("secret"));
    }
}
