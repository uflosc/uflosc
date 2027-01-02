// SPDX-License-Identifier: AGPL-3.0-or-later
//! Who may reach whom. In an open network everybody in it; everything else needs a [`Rule`]. Rules only allow, so their
//! order means nothing, and answers belong to what they allow. [`Cloud::may`] is the one place that knows what follows.

use std::{collections::BTreeSet, fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::{
    Checked, Cloud, DomainError, Result, Vm,
    misfit::{At, misfit},
    missing,
};

/// The most rules a cloud has.
pub const RULES_MAX: usize = 512;

/// The most services a rule has.
pub const SERVICES_MAX: usize = 32;

/// The longest note of a rule, in characters.
pub const NOTE_MAX: usize = 200;

/// One end of a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Side {
    /// Every machine of a network. Towards another network, those that have it as their first.
    Network {
        /// Its id.
        id: String,
    },
    /// One machine.
    Vm {
        /// Its id.
        id: String,
    },
    /// A device of somebody. It only begins; nobody is let to one.
    Device {
        /// Its id.
        id: String,
    },
}

/// What a rule lets through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Service {
    /// TCP to these ports.
    Tcp {
        /// The first.
        from: u16,
        /// The last; the same for one port.
        to: u16,
    },
    /// UDP to these ports.
    Udp {
        /// The first.
        from: u16,
        /// The last; the same for one port.
        to: u16,
    },
    /// Asking whether somebody is there.
    Ping,
    /// Everything.
    All,
}

/// Allows one side to reach the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Rule {
    /// Unique in the cloud.
    pub id: String,
    /// Who begins.
    pub from: Side,
    /// Who is reached.
    pub to: Side,
    /// With what, 1 to 32.
    pub services: Vec<Service>,
    /// What it is for, on one line.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub note: String,
}

/// One thing to ask [`Cloud::may`] about, written `tcp/5432`, `udp/53` or `ping`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// TCP to a port.
    Tcp(u16),
    /// UDP to a port.
    Udp(u16),
    /// Asking whether somebody is there.
    Ping,
}

impl FromStr for Probe {
    type Err = DomainError;

    fn from_str(text: &str) -> Result<Self> {
        let port = |port: &str| {
            let digits = port.bytes().all(|b| b.is_ascii_digit());
            port.parse().ok().filter(|port| digits && *port > 0)
        };
        let probe = match text.split_once('/') {
            Some(("tcp", number)) => port(number).map(Probe::Tcp),
            Some(("udp", number)) => port(number).map(Probe::Udp),
            None if text == "ping" => Some(Probe::Ping),
            _ => None,
        };
        probe.ok_or_else(|| DomainError::Service(text.to_owned()))
    }
}

impl fmt::Display for Probe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Probe::Tcp(port) => write!(f, "tcp/{port}"),
            Probe::Udp(port) => write!(f, "udp/{port}"),
            Probe::Ping => f.write_str("ping"),
        }
    }
}

/// Written like a [`Probe`], with the last port after a `-` if there are several.
impl fmt::Display for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut ports = |kind, from, to| match from == to {
            true => write!(f, "{kind}/{from}"),
            false => write!(f, "{kind}/{from}-{to}"),
        };
        match self {
            Service::Tcp { from, to } => ports("tcp", from, to),
            Service::Udp { from, to } => ports("udp", from, to),
            Service::Ping => f.write_str("ping"),
            Service::All => f.write_str("all"),
        }
    }
}

impl FromStr for Service {
    type Err = DomainError;

    fn from_str(text: &str) -> Result<Self> {
        if text == "all" {
            return Ok(Service::All);
        }
        let several = text.split_once('-').and_then(|(first, to)| {
            let kind = first.split_once('/')?.0;
            Some((first.parse::<Probe>().ok()?, format!("{kind}/{to}").parse::<Probe>().ok()?))
        });
        match several.map_or_else(|| text.parse().map(|probe| (probe, probe)), Ok)? {
            (Probe::Tcp(from), Probe::Tcp(to)) => Ok(Service::Tcp { from, to }),
            (Probe::Udp(from), Probe::Udp(to)) => Ok(Service::Udp { from, to }),
            _ => Ok(Service::Ping),
        }
    }
}

impl Service {
    pub(crate) fn covers(&self, probe: Probe) -> bool {
        match (self, probe) {
            (Service::All, _) | (Service::Ping, Probe::Ping) => true,
            (Service::Tcp { from, to }, Probe::Tcp(port)) | (Service::Udp { from, to }, Probe::Udp(port)) => {
                (*from..=*to).contains(&port)
            }
            _ => false,
        }
    }
}

/// Why a machine may reach another, or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Why {
    /// Yes: it is the same machine.
    Itself,
    /// Yes: both are in this open network.
    OpenNetwork {
        /// Its id.
        id: String,
    },
    /// Yes: this rule allows it.
    Rule {
        /// Its id.
        id: String,
    },
    /// No: this machine is in no network.
    NoNetwork {
        /// Its id.
        vm: String,
    },
    /// No: no rule allows it.
    NoRule,
    /// Yes: it is outside the cloud, and this network lets it go there; none: no network is asked.
    Outside {
        /// Its id.
        id: Option<String>,
    },
    /// No: it is outside the cloud, and this network does not let it go there.
    NotOutside {
        /// Its id.
        id: String,
    },
}

impl Why {
    /// Whether it is a yes.
    pub fn allowed(&self) -> bool {
        matches!(self, Why::Itself | Why::OpenNetwork { .. } | Why::Rule { .. } | Why::Outside { .. })
    }
}

/// The networks both machines are in.
pub fn shared<'a>(one: &'a Vm, other: &Vm) -> BTreeSet<&'a str> {
    let meets = |id: &&str| other.interfaces.iter().any(|at| at.network == *id);
    one.interfaces.iter().map(|at| at.network.as_str()).filter(meets).collect()
}

impl Cloud {
    /// Whether the plan lets the machine `from` begin to talk to the machine `to`. Whether both run, and whether their
    /// hosts are linked, is not asked.
    ///
    /// Machines that share networks talk there. Others talk from the first network of the one to the first of the
    /// other: that is the way a machine answers.
    pub fn may(&self, from: &str, to: &str, probe: Probe) -> Result<Why> {
        let (from, to) = (missing(self.vms.get(from), "machine", from)?, missing(self.vms.get(to), "machine", to)?);
        if from.id == to.id {
            return Ok(Why::Itself);
        }
        for vm in [from, to] {
            if vm.interfaces.is_empty() {
                return Ok(Why::NoNetwork { vm: vm.id.clone() });
            }
        }
        let open = |id: &&str| self.networks.get(*id).is_some_and(|network| !network.closed);
        if let Some(id) = shared(from, to).into_iter().find(open) {
            return Ok(Why::OpenNetwork { id: id.to_owned() });
        }
        let covers = |rule: &&Rule| rule.services.iter().any(|service| service.covers(probe));
        let rule = self.rules_between(from, to).find(covers);
        Ok(rule.map_or(Why::NoRule, |rule| Why::Rule { id: rule.id.clone() }))
    }

    /// The rules that let `from` begin to talk to `to`, with whatever. In an open network they need none.
    pub fn rules_between<'a>(&'a self, from: &'a Vm, to: &'a Vm) -> impl Iterator<Item = &'a Rule> {
        let mut ways: Vec<(&str, &str)> = shared(from, to).into_iter().map(|id| (id, id)).collect();
        if let (true, Some(first), Some(last)) = (ways.is_empty(), from.interfaces.first(), to.interfaces.first()) {
            ways.push((&first.network, &last.network));
        }
        let is = |side: &Side, vm: &Vm, network: &str| match side {
            Side::Vm { id } => *id == vm.id,
            Side::Network { id } => id == network,
            Side::Device { .. } => false,
        };
        self.rules
            .values()
            .filter(move |rule| ways.iter().any(|(first, last)| is(&rule.from, from, first) && is(&rule.to, to, last)))
    }

    /// Whether some rule means this machine, itself or with one of its networks.
    pub fn is_ruled(&self, vm: &Vm) -> bool {
        self.rules.values().flat_map(|rule| [&rule.from, &rule.to]).any(|side| match side {
            Side::Vm { id } => *id == vm.id,
            Side::Network { id } => vm.interfaces.iter().any(|at| at.network == *id),
            Side::Device { .. } => false,
        })
    }

    fn side_name(&self, side: &Side) -> String {
        let (name, id) = match side {
            Side::Network { id } => (self.networks.get(id).map(|network| &network.name), id),
            Side::Vm { id } => (self.vms.get(id).map(|vm| &vm.name), id),
            Side::Device { id } => (self.devices.get(id).map(|device| &device.name), id),
        };
        name.unwrap_or(id).clone()
    }

    /// What to call a rule: `web → db`, with an id where something is gone.
    pub fn rule_name(&self, rule: &Rule) -> String {
        format!("{} → {}", self.side_name(&rule.from), self.side_name(&rule.to))
    }

    /// What something in the cloud is called, by its id.
    pub fn name_of(&self, id: &str) -> Option<String> {
        let named = [
            self.networks.get(id).map(|network| &network.name),
            self.vms.get(id).map(|vm| &vm.name),
            self.hosts.get(id).map(|host| &host.name),
            self.guests.get(id).map(|guest| &guest.name),
            self.records.get(id).map(|record| &record.name),
            self.devices.get(id).map(|device| &device.name),
        ];
        let named = named.into_iter().flatten().next().cloned();
        let transfer = || self.transfers.get(id).map(|transfer| transfer.called());
        let copy = || self.copies.get(id).map(|copy| copy.zone.clone());
        let dynamic = || self.dynamics.get(id).map(|one| one.name.clone());
        let announced = || self.announcements.get(id).map(|one| one.name.clone());
        let redirect = || self.redirects.get(id).map(|redirect| redirect.called().to_owned());
        let rule = || self.rules.get(id).map(|rule| self.rule_name(rule));
        named.or_else(rule).or_else(transfer).or_else(copy).or_else(dynamic).or_else(announced).or_else(redirect)
    }

    /// Refuses to go on if a rule names this side.
    pub(crate) fn check_unruled(&self, side: &Side) -> Result<()> {
        match self.rules.values().find(|rule| rule.from == *side || rule.to == *side) {
            Some(rule) => Err(DomainError::InUse(self.side_name(side), format!("the rule {:?}", self.rule_name(rule)))),
            None => Ok(()),
        }
    }

    pub(crate) fn check_rule(&self, rule: &Rule) -> Checked {
        if !self.rules.contains_key(&rule.id) && self.rules.len() >= RULES_MAX {
            return Err(DomainError::Size("a cloud has at most 512 rules").into());
        }
        let needs = |field: &str, what| misfit(field, DomainError::Rule(self.rule_name(rule), what));
        for (field, side) in [("from", &rule.from), ("to", &rule.to)] {
            match side {
                Side::Network { id } => missing(self.networks.get(id), "network", id).map(drop).at(field)?,
                Side::Vm { id } if missing(self.vms.get(id), "machine", id).at(field)?.interfaces.is_empty() => {
                    return needs(field, "its machines to be in a network");
                }
                Side::Vm { .. } => {}
                Side::Device { .. } if field == "to" => {
                    return needs(field, "a machine or a network: nobody is let to a device");
                }
                Side::Device { id } => missing(self.devices.get(id), "device", id).map(drop).at(field)?,
            }
        }
        if rule.from == rule.to && matches!(rule.from, Side::Vm { .. }) {
            return needs("to", "two machines: one always reaches itself");
        }
        if !(1..=SERVICES_MAX).contains(&rule.services.len()) {
            return needs("services", "1 to 32 services");
        }
        let ports = |service: &Service| match service {
            Service::Tcp { from, to } | Service::Udp { from, to } => *from > 0 && from <= to,
            Service::Ping | Service::All => true,
        };
        if let Some(at) = rule.services.iter().position(|service| !ports(service)) {
            return needs(&format!("services.{at}"), "ports from 1 to 65535, the first not after the last");
        }
        if rule.note.chars().count() > NOTE_MAX || rule.note.chars().any(char::is_control) {
            return needs("note", "a note on one line, of at most 200 characters");
        }
        Ok(())
    }

    /// Takes out the rules that name something that is gone.
    pub(crate) fn drop_rules(&mut self, side: &Side) {
        self.rules.retain(|_, rule| rule.from != *side && rule.to != *side);
    }
}
