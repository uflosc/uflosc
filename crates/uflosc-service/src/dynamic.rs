// SPDX-License-Identifier: AGPL-3.0-or-later
//! Devices elsewhere that report their own address, for one name each (`uflosc_core::Dynamic`). Who may is in the plan, as
//! the hash of a random password; what they report is not: it is kept beside the journal, so a change that comes every
//! night leaves no trace there.

use std::{collections::BTreeMap, net::IpAddr};

use kernoid_core::base64url;
use kernoid_crypt::secret;
use uflosc_core::{Change, DomainError, Dynamic, Updates, on_the_internet, on_the_internet_v6};
use uflosc_store::Addresses;

use crate::{Actor, AppError, Result, Role, Workspace, new_id};

/// How often a device may report another address: this far apart on average, and so many at once.
pub(crate) const CHANGE_EVERY_MS: u64 = 10_000;
pub(crate) const CHANGES_AT_ONCE: u64 = 5;

/// The same for wrong passwords of one sender. Nobody guesses 256 bits: this is for devices that do not stop by themselves.
const WRONG_EVERY_MS: u64 = 60_000;
const WRONG_AT_ONCE: u64 = 10;
/// How many senders are remembered at most.
const SENDERS_MAX: usize = 1024;

/// How often something may happen.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Pace {
    /// When all of it would be used up again.
    free_ms: u64,
}

impl Pace {
    /// Whether it may happen now; then it has.
    pub fn allows(&mut self, now_ms: u64, every_ms: u64, at_once: u64) -> bool {
        if self.free_ms > now_ms + (at_once - 1) * every_ms {
            return false;
        }
        self.free_ms = self.free_ms.max(now_ms) + every_ms;
        true
    }
}

/// What a device said last. In memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// When, in milliseconds since 1970.
    pub at_ms: u64,
    /// Why it was not taken, in English.
    pub problem: Option<String>,
}

/// What is remembered of the devices until the next start.
#[derive(Debug, Default)]
pub(crate) struct Devices {
    said: BTreeMap<String, Said>,
    changes: BTreeMap<String, Pace>,
    wrong: BTreeMap<IpAddr, Pace>,
}

/// What a device asks for.
#[derive(Debug, Clone, Default)]
pub struct Reported {
    /// The names, as it wrote them.
    pub names: Vec<String>,
    /// The addresses. None: the one it asks from.
    pub addresses: Option<Vec<String>>,
    /// Whether these are all it has: one that is not among them is gone. Otherwise only its own kind changes.
    pub all: bool,
}

/// What came of it, for one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The name leads to these now.
    Good(Vec<IpAddr>),
    /// It did already.
    Unchanged(Vec<IpAddr>),
    /// This device has no such name.
    NoSuchName,
    /// Too often.
    TooOften,
    /// This is no address others reach, or it could not be kept.
    Refused,
}

/// Whoever asks is not known, or the password is another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stranger {
    /// So.
    Wrong,
    /// For the how manieth time.
    TooOften,
}

fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => on_the_internet(address),
        IpAddr::V6(address) => on_the_internet_v6(address),
    }
}

/// Everybody in one network of IPv6 is one sender.
fn sender(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(address) => std::net::Ipv6Addr::from_bits(address.to_bits() & !u128::from(u64::MAX)).into(),
        v4 => v4,
    }
}

fn random<T>(made: std::result::Result<T, secret::NoRandomness>) -> Result<T> {
    Ok(made.map_err(|_| DomainError::Size("this computer gives no random numbers"))?)
}

/// A new password and its hash.
fn password() -> Result<(String, String)> {
    let password = random(secret::token())?;
    let hash = base64url(&secret::lookup_hash(&password));
    Ok((password, hash))
}

impl Workspace {
    /// Lets a device elsewhere say where a name leads. Returns its password too: nobody sees that again.
    pub fn add_dynamic(&mut self, actor: &Actor, name: String) -> Result<(Dynamic, String)> {
        actor.needs(Role::Admin)?;
        let (password, hash) = password()?;
        // Without what is mistaken for something else: it may have to be typed.
        let user = random(secret::code(b"abcdefghijkmnpqrstuvwxyz23456789", 12))?;
        let dynamic = Dynamic { id: new_id(), name, user, hash };
        self.change(actor, Change::DynamicSet { dynamic: dynamic.clone() })?;
        Ok((dynamic, password))
    }

    /// Gives a device another password. The one before is worth nothing from now on; the address stays.
    pub fn renew_dynamic(&mut self, actor: &Actor, id: &str) -> Result<(Dynamic, String)> {
        actor.needs(Role::Admin)?;
        let known = self.cloud.dynamics.get(id).cloned();
        let known = known.ok_or_else(|| DomainError::Missing("name whose address changes", id.to_owned()))?;
        let (password, hash) = password()?;
        let dynamic = Dynamic { hash, ..known };
        self.change(actor, Change::DynamicSet { dynamic: dynamic.clone() })?;
        Ok((dynamic, password))
    }

    /// Says where devices report; none: nowhere.
    pub fn set_updates(&mut self, actor: &Actor, updates: Option<Updates>) -> Result<()> {
        self.change(actor, Change::UpdatesSet { updates })
    }

    /// Where a name leads that a device reports; none: it has said nothing yet.
    pub fn reported(&self, id: &str) -> Option<&Addresses> {
        self.journal.addresses(id)
    }

    /// What a device said last, since the management layer started.
    pub fn said(&self, id: &str) -> Option<&Said> {
        self.devices.said.get(id)
    }

    /// Forgets what belongs to devices that are not in the plan any more.
    pub(crate) fn forget_devices(&mut self) {
        let there = |id: &String| self.cloud.dynamics.contains_key(id);
        self.devices.said.retain(|id, _| there(id));
        self.devices.changes.retain(|id, _| there(id));
        let moves = |id: &String| self.cloud.hosts.get(id).is_some_and(|host| host.changing.is_some());
        // What cannot be written now goes with the next one.
        let _ = self.journal.keep_addresses(|id| there(id) || moves(id));
    }

    /// The names whose addresses are reported, with what they are.
    pub(crate) fn reported_in<'a>(&'a self, zone: &'a str) -> impl Iterator<Item = (String, IpAddr)> + 'a {
        let inside = self.cloud.dynamics.values().filter(|one| uflosc_core::within(&one.name, zone));
        let at = |one: &'a Dynamic| {
            let addresses = self.reported(&one.id).into_iter().flat_map(Addresses::all);
            addresses.map(|address| (one.name.clone(), address))
        };
        inside.flat_map(at)
    }

    /// Takes what a device reports that showed itself as `user` with this password, from this address.
    pub fn report_address(
        &mut self,
        (user, password): (&str, &str),
        from: IpAddr,
        reported: &Reported,
        now_ms: u64,
    ) -> std::result::Result<Vec<Outcome>, Stranger> {
        let from = from.to_canonical();
        let hash = base64url(&secret::lookup_hash(password));
        let known = self.cloud.dynamics.values().find(|one| one.user == user);
        let Some(device) = known.filter(|one| secret::eq(one.hash.as_bytes(), hash.as_bytes())).cloned() else {
            if let Some(id) = known.map(|one| one.id.clone()) {
                self.say(&id, now_ms, Some("another password than the one of this device".into()));
            }
            return Err(self.stranger(from, now_ms));
        };
        let named = |name: &String| name.trim().trim_end_matches('.').eq_ignore_ascii_case(&device.name);
        if !reported.names.iter().any(named) {
            self.say(&device.id, now_ms, Some(format!("it reports for another name than {}", device.name)));
            return Ok(reported.names.iter().map(|_| Outcome::NoSuchName).collect());
        }
        let outcome = match self.take_address(&device, from, reported, now_ms) {
            Ok(outcome) => {
                let often = (outcome == Outcome::TooOften).then(|| "it reports another address too often".into());
                self.say(&device.id, now_ms, often);
                outcome
            }
            Err(problem) => {
                self.say(&device.id, now_ms, Some(problem));
                Outcome::Refused
            }
        };
        let for_each = |name| if named(name) { outcome.clone() } else { Outcome::NoSuchName };
        Ok(reported.names.iter().map(for_each).collect())
    }

    fn say(&mut self, id: &str, at_ms: u64, problem: Option<String>) {
        self.devices.said.insert(id.to_owned(), Said { at_ms, problem });
    }

    fn stranger(&mut self, from: IpAddr, now_ms: u64) -> Stranger {
        let wrong = &mut self.devices.wrong;
        if wrong.len() >= SENDERS_MAX {
            wrong.retain(|_, pace| pace.free_ms > now_ms);
        }
        let from = sender(from);
        if wrong.len() >= SENDERS_MAX && !wrong.contains_key(&from) {
            return Stranger::Wrong;
        }
        match wrong.entry(from).or_default().allows(now_ms, WRONG_EVERY_MS, WRONG_AT_ONCE) {
            true => Stranger::Wrong,
            false => Stranger::TooOften,
        }
    }

    fn take_address(
        &mut self,
        device: &Dynamic,
        from: IpAddr,
        reported: &Reported,
        now_ms: u64,
    ) -> std::result::Result<Outcome, String> {
        let addresses = match &reported.addresses {
            None => vec![from],
            Some(said) => {
                let said = said.iter().map(|text| text.trim()).filter(|text| !text.is_empty());
                // What is wrong with it is said without repeating it: it can be anything.
                let read = said.map(|text| text.parse::<IpAddr>().map(|address| address.to_canonical()));
                read.collect::<std::result::Result<Vec<_>, _>>().map_err(|_| "it reports what is no address")?
            }
        };
        if let Some(inside) = addresses.iter().find(|address| !public(**address)) {
            return Err(format!("it reports {inside}, which nobody reaches from outside"));
        }
        let before = self.reported(&device.id).cloned().unwrap_or_default();
        let mut after = Addresses { ipv4: None, ipv6: None, ..before };
        for address in &addresses {
            let second = match *address {
                IpAddr::V4(address) => after.ipv4.replace(address).is_some_and(|other| other != address),
                IpAddr::V6(address) => after.ipv6.replace(address).is_some_and(|other| other != address),
            };
            if second {
                return Err("it reports two addresses of the same kind".into());
            }
        }
        if addresses.is_empty() {
            return Err("it reports no address".into());
        }
        if !reported.all {
            after.ipv4 = after.ipv4.or(before.ipv4);
            after.ipv6 = after.ipv6.or(before.ipv6);
        }
        if after == before {
            return Ok(Outcome::Unchanged(after.all().collect()));
        }
        let pace = self.devices.changes.entry(device.id.clone()).or_default();
        if !pace.allows(now_ms, CHANGE_EVERY_MS, CHANGES_AT_ONCE) {
            return Ok(Outcome::TooOften);
        }
        after.changed_ms = now_ms;
        let kept = self.journal.set_addresses(&device.id, after);
        kept.map_err(|error| format!("its address cannot be kept: {}", AppError::from(error)))?;
        Ok(Outcome::Good(after.all().collect()))
    }
}
