// SPDX-License-Identifier: AGPL-3.0-or-later
//! The workspace of uflosc: every command and query. The terminal interface, the API and the command line work
//! through it only – never with the store or the domain on their own.
//!
//! What should be is in the journal. What is – who reported when, and which invites are open – is in memory only: a
//! restart asks the agents again, and closes the invites.

use std::{collections::BTreeMap, path::Path};

use kernoid_base::uuid7;
use kernoid_crypt::pq::HybridKeys;
use serde::{Deserialize, Serialize};
use uflosc_core::{Change, Cloud, DomainError, Guest, Interface, Network, Place, Vm};
use uflosc_protocol::{
    AGENT, CLOCK_SKEW_MS, Envelope, Facts, Invite, Join, Orders, ProtocolError, REPORT_EVERY_S, Report, Settings,
    Welcome, key_text, new_secret,
};
use uflosc_store::{Journal, StoreError};

pub use uflosc_store::{Entry, now_ms};

/// Why a command did not happen.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// What was asked is not valid.
    #[error(transparent)]
    Invalid(#[from] DomainError),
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
    /// What they may do.
    pub role: Role,
}

impl Actor {
    /// Whoever sits at the device, without a login.
    pub fn local() -> Self {
        Actor { id: "local".into(), name: None, role: Role::Admin }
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

/// The most hours an invite is open.
pub const INVITE_HOURS_MAX: u64 = 24 * 7;

/// One workspace: the cloud and what can be done with it.
#[derive(Debug)]
pub struct Workspace {
    journal: Journal,
    cloud: Cloud,
    invites: BTreeMap<String, Open>,
    presence: BTreeMap<String, Presence>,
}

/// A new id.
pub fn new_id() -> String {
    uuid7(now_ms())
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    fn with(journal: Journal, cloud: Cloud) -> Self {
        Workspace { journal, cloud, invites: BTreeMap::new(), presence: BTreeMap::new() }
    }

    /// A new, empty workspace in memory.
    pub fn new() -> Self {
        Self::with(Journal::memory(), Cloud::default())
    }

    /// The workspace kept in `folder`, made if it is not there.
    pub fn open(folder: &Path) -> Result<Self> {
        let (journal, cloud) = Journal::open(folder)?;
        Ok(Self::with(journal, cloud))
    }

    /// The cloud as it should be.
    pub fn cloud(&self) -> &Cloud {
        &self.cloud
    }

    /// What the agents said last, by guest.
    pub fn presence(&self) -> &BTreeMap<String, Presence> {
        &self.presence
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

    /// Makes a change: checked, written, then applied. Every way to change the cloud ends here.
    pub fn change(&mut self, actor: &Actor, change: Change) -> Result<()> {
        actor.needs(match change {
            Change::HostSet { .. } | Change::HostRemoved { .. } => Role::Admin,
            Change::GuestSet { .. } | Change::GuestRemoved { .. } => Role::Admin,
            _ => Role::Operator,
        })?;
        self.write(&actor.id, change)
    }

    fn write(&mut self, by: &str, change: Change) -> Result<()> {
        self.cloud.check(&change)?;
        self.journal.append(&Entry { change: change.clone(), by: by.to_owned() })?;
        self.cloud.apply(change);
        self.presence.retain(|id, _| self.cloud.guests.contains_key(id));
        self.invites.retain(|_, open| open.vm.as_ref().is_none_or(|vm| self.cloud.vms.contains_key(vm)));
        Ok(())
    }

    /// Makes a network; without addresses it gets the next free ones.
    pub fn add_network(&mut self, actor: &Actor, name: &str, cidr: Option<uflosc_core::Cidr>) -> Result<Network> {
        let cidr = cidr.map_or_else(|| self.cloud.free_cidr(), Ok)?;
        let network = Network { id: new_id(), name: name.trim().to_owned(), cidr };
        self.change(actor, Change::NetworkSet { network: network.clone() })?;
        Ok(network)
    }

    /// Makes or changes a machine and puts it into `networks`: it keeps the addresses it has and gets a free one in
    /// every other network.
    pub fn set_vm(&mut self, actor: &Actor, mut vm: Vm, networks: &[String]) -> Result<Vm> {
        let before = self.cloud.vms.get(&vm.id).map(|vm| vm.interfaces.clone()).unwrap_or_default();
        vm.interfaces.clear();
        for network in networks {
            if vm.interfaces.iter().any(|interface| interface.network == *network) {
                continue;
            }
            let kept = before.iter().find(|interface| interface.network == *network).map(|i| i.address);
            let address = kept.map_or_else(|| self.cloud.free_address(network, &vm.id), Ok)?;
            vm.interfaces.push(Interface { network: network.clone(), address });
        }
        self.change(actor, Change::VmSet { vm: vm.clone() })?;
        Ok(vm)
    }

    /// Moves something in the designer.
    pub fn place(&mut self, actor: &Actor, id: &str, place: Place) -> Result<()> {
        self.change(actor, Change::Moved { id: id.to_owned(), place })
    }

    /// Opens an invite for one machine, to be used once within `hours`. With `vm`, the guest becomes that machine.
    pub fn invite(&mut self, actor: &Actor, url: &str, vm: Option<String>, hours: u64) -> Result<(Invite, u64)> {
        actor.needs(Role::Admin)?;
        if let Some(id) = &vm {
            self.cloud.vms.get(id).ok_or_else(|| DomainError::Missing("machine", id.clone()))?;
        }
        let now = now_ms();
        self.invites.retain(|_, open| open.until_ms > now);
        let until_ms = now + hours.clamp(1, INVITE_HOURS_MAX) * 3_600_000;
        let (id, secret) = (new_id(), new_secret()?);
        self.invites.insert(id.clone(), Open { secret: secret.clone(), until_ms, vm });
        Ok((Invite { url: url.to_owned(), id, secret, cloud: self.keys().verifying().id() }, until_ms))
    }

    /// The machine a new guest is: the invite's, else the one of the same name nobody else is.
    fn machine_of(&self, invited: Option<String>, facts: &Facts) -> Option<String> {
        let free = |id: &String| !self.cloud.guests.values().any(|guest| guest.vm.as_ref() == Some(id));
        let named = || self.cloud.vms.values().find(|vm| vm.name == facts.name()).map(|vm| vm.id.clone());
        invited.or_else(|| named().filter(free))
    }

    /// Lets an agent in that has an open invite. A guest an invited machine had before is replaced.
    pub fn join(&mut self, envelope: &Envelope) -> Result<Envelope> {
        const CLOSED: AppError = AppError::Refused("the invite is not open (any more) – make a new one");
        let now = now_ms();
        let asked: Join = envelope.peek()?;
        let open = self.invites.get(&asked.invite).filter(|open| open.until_ms > now).ok_or(CLOSED)?;
        if !envelope.proves(&open.secret) {
            return Err(CLOSED);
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
        let guest = Guest { id: id.clone(), name: join.facts.name().to_owned(), key, vm };
        self.write(&id, Change::GuestSet { guest })?;
        self.invites.remove(&asked.invite);
        Ok(Envelope::seal(&Welcome { guest: id, answers_ms: join.time_ms }, self.keys()))
    }

    /// The settings a guest should have; none while it is no machine of the cloud.
    fn settings(&self, guest: &Guest) -> Option<Settings> {
        let vm = self.cloud.vms.get(guest.vm.as_ref()?)?;
        Some(Settings { ssh_keys: vm.ssh_keys.clone() })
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
        let settings = self.settings(guest);
        let settled = report.problem.is_none()
            && settings.as_ref().is_none_or(|settings| report.applied == Some(settings.revision()));
        let presence = Presence {
            seen_ms: now,
            settled,
            problem: report.problem,
            reported_ms: report.time_ms,
            facts: report.facts,
        };
        let orders = Orders { guest: guest.id.clone(), answers_ms: report.time_ms, settings };
        self.presence.insert(guest.id.clone(), presence);
        Ok(Envelope::seal(&orders, self.keys()))
    }
}

#[cfg(test)]
mod tests;
