// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rules of the plan between networks, on one host. The cloud names machines and networks; the agent finds out which
//! addresses those have here **now** – a machine keeps its cards until it is started anew, whatever the plan says since –
//! and writes that down ([`FILE`]). `uflosc-guard.service` has the rights for the firewall and reads it: addresses, ports
//! and nothing else. The chains around it are in `nix/link.nix`.
//!
//! What follows from a rule, `Cloud::may` in `uflosc-core` says; this does the same. In a closed network the host stands
//! between the machines (`network.rs`), so it is asked there too. Rules to machines on other hosts: OPEN.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
};

use anyhow::bail;
use serde::{Deserialize, Serialize};
use uflosc_protocol::{Rules, Service, Side};

use crate::network::{Card, key_of};

/// The rules, in the folder of the networks.
pub const FILE: &str = "rules";

/// What is written down.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    /// What the cloud said.
    pub orders: Rules,
    /// The machines of the plan that are here: their ids here, by those of the cloud.
    pub machines: BTreeMap<String, String>,
    /// What follows for the firewall.
    pub firewall: Firewall,
    /// What follows for the names.
    pub names: Vec<Across>,
}

/// What the firewall lets through from one network to another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Firewall {
    /// The networks whose machines all reach each other, by their keys here. All others are closed.
    pub open: BTreeSet<String>,
    /// Machines that share a network: they talk there, not here.
    pub neighbours: Vec<(Ipv4Addr, BTreeSet<Ipv4Addr>)>,
    /// From any of the first to any of the second.
    pub allowed: Vec<(BTreeSet<Ipv4Addr>, BTreeSet<Ipv4Addr>, Vec<Service>)>,
}

/// A machine of another network that some in this one may reach, so that they find it by name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Across {
    /// The network that asks, by its key here.
    pub asks: String,
    /// The name of the machine's network.
    pub network: String,
    /// Its name.
    pub name: String,
    /// Its address.
    pub address: Ipv4Addr,
}

/// A machine of the plan on this host.
#[derive(Debug, Clone)]
pub struct Known {
    /// Its id in the cloud.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its cards: those it runs with, or had last.
    pub cards: Vec<Card>,
    /// Whether it runs, or is about to.
    pub runs: bool,
}

/// Whether a side of a rule is this machine with this card.
fn is(side: &Side, known: &Known, card: &Card) -> anyhow::Result<bool> {
    Ok(match side {
        Side::Network { id } => card.network.key == key_of(id)?,
        Side::Machine { id } => known.id == *id,
    })
}

type At<'a> = (&'a Known, &'a Card);

/// Those of `all` that a side of a rule means.
fn side<'a>(side: &Side, all: &[At<'a>]) -> anyhow::Result<Vec<At<'a>>> {
    let mut found = Vec::new();
    for (known, card) in all {
        if is(side, known, card)? {
            found.push((*known, *card));
        }
    }
    Ok(found)
}

fn running(side: &[At<'_>]) -> BTreeSet<Ipv4Addr> {
    side.iter().filter(|(known, _)| known.runs).map(|(_, card)| card.address).collect()
}

/// What rules mean for the machines that are here. Only machines that run count for the firewall: the address of
/// another may be somebody else's by now.
pub fn resolve(orders: &Rules, machines: &[Known]) -> anyhow::Result<(Firewall, Vec<Across>)> {
    let open = orders.open.iter().map(|id| key_of(id)).collect::<anyhow::Result<BTreeSet<_>>>()?;
    // Between networks, the first of a machine counts.
    let first: Vec<At<'_>> = machines.iter().filter_map(|known| Some((known, known.cards.first()?))).collect();
    let mut closed: BTreeMap<&str, Vec<At<'_>>> = BTreeMap::new();
    for (known, card) in machines.iter().flat_map(|known| known.cards.iter().map(move |card| (known, card))) {
        if !open.contains(&card.network.key) {
            closed.entry(&card.network.key).or_default().push((known, card));
        }
    }
    let (mut allowed, mut names, mut across) = (Vec::new(), BTreeMap::new(), false);
    for order in &orders.allowed {
        let mut allow = |from: &[At<'_>], to: &[At<'_>]| {
            let (from, to) = (running(from), running(to));
            let any = !from.is_empty() && !to.is_empty();
            if any {
                allowed.push((from, to, order.services.clone()));
            }
            any
        };
        // Within a closed network, whichever of a machine's it is.
        for all in closed.values() {
            allow(&side(&order.from, all)?, &side(&order.to, all)?);
        }
        let (from, to) = (side(&order.from, &first)?, side(&order.to, &first)?);
        let (Some((_, asks)), Some((_, there))) = (from.first(), to.first()) else { continue };
        if asks.network.key == there.network.key {
            continue;
        }
        across |= allow(&from, &to);
        // One that is off keeps its name, unless another has that by now.
        for runs in [true, false] {
            for (known, card) in to.iter().filter(|(known, _)| known.runs == runs) {
                let key = (asks.network.key.clone(), card.network.name.clone(), known.name.clone());
                names.entry(key).or_insert(card.address);
            }
        }
    }
    let mut neighbours = Vec::new();
    if across {
        let shares = |a: &Known, b: &Known| {
            a.cards.iter().any(|card| b.cards.iter().any(|other| other.network.key == card.network.key))
        };
        for (known, card) in first.iter().filter(|(known, _)| known.runs) {
            let meets =
                |(other, at): &&At<'_>| other.runs && at.network.key != card.network.key && shares(known, other);
            let others: BTreeSet<_> = first.iter().filter(meets).map(|(_, at)| at.address).collect();
            if !others.is_empty() {
                neighbours.push((card.address, others));
            }
        }
    }
    let across = |((asks, network, name), address)| Across { asks, network, name, address };
    Ok((Firewall { open, neighbours, allowed }, names.into_iter().map(across).collect()))
}

fn list(addresses: &BTreeSet<Ipv4Addr>) -> String {
    addresses.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

impl Firewall {
    /// What the firewall is told, all at once.
    pub fn text(&self) -> anyhow::Result<String> {
        let mut text = String::from("flush chain inet uflosc allowed\ntable inet uflosc {\n  chain allowed {\n");
        for (address, others) in &self.neighbours {
            text.push_str(&format!("    ip saddr {address} ip daddr {{ {} }} return\n", list(others)));
        }
        for (from, to, services) in &self.allowed {
            for service in services {
                let ports = |name: &str, from: u16, to: u16| match (1..=to).contains(&from) {
                    true => Ok(format!("{name} dport {from}-{to} ")),
                    false => bail!("{from}-{to} are no ports"),
                };
                let what = match *service {
                    Service::Tcp { from, to } => ports("tcp", from, to)?,
                    Service::Udp { from, to } => ports("udp", from, to)?,
                    Service::Ping => "icmp type echo-request ".into(),
                    Service::All => String::new(),
                };
                text.push_str(&format!("    ip saddr {{ {} }} ip daddr {{ {} }} {what}accept\n", list(from), list(to)));
            }
        }
        text.push_str("  }\n}\n");
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use uflosc_protocol::{Allowed, Attached};

    use super::*;
    use crate::network::cards;

    /// A machine in networks named like their ids, each with its number in `10.10.<network>.<last>`.
    fn known(id: &str, networks: &[(&str, u8)], last: u8, runs: bool) -> Known {
        let at = |(name, third): &(&str, u8)| Attached {
            id: (*name).into(),
            name: (*name).into(),
            cidr: format!("10.10.{third}.0/24"),
            address: [10, 10, *third, last].into(),
        };
        let cards = cards(&networks.iter().map(at).collect::<Vec<_>>(), &[]).unwrap();
        Known { id: id.into(), name: id.into(), cards, runs }
    }

    const FRONT: (&str, u8) = ("front", 0);
    const BACK: (&str, u8) = ("back", 1);

    fn network(id: &str) -> Side {
        Side::Network { id: id.into() }
    }

    fn machine(id: &str) -> Side {
        Side::Machine { id: id.into() }
    }

    fn allow(from: Side, to: Side, services: &[Service]) -> Allowed {
        Allowed { from, to, services: services.to_vec() }
    }

    /// These rules, while both networks are open.
    fn open(allowed: &[Allowed]) -> Rules {
        Rules { open: vec!["front".into(), "back".into()], allowed: allowed.to_vec() }
    }

    const POSTGRES: Service = Service::Tcp { from: 5432, to: 5432 };

    #[test]
    fn a_rule_becomes_addresses_and_names() {
        let machines = [known("web", &[FRONT], 2, true), known("db", &[BACK], 3, true), known("x", &[], 0, true)];
        let services = [POSTGRES, Service::Udp { from: 1, to: 9 }, Service::Ping, Service::All];
        let (firewall, names) =
            resolve(&open(&[allow(machine("web"), network("back"), &services)]), &machines).unwrap();
        let text = firewall.text().unwrap();
        let line = |what: &str| format!("    ip saddr {{ 10.10.0.2 }} ip daddr {{ 10.10.1.3 }} {what}accept\n");
        let lines = ["tcp dport 5432-5432 ", "udp dport 1-9 ", "icmp type echo-request ", ""].map(line).concat();
        assert!(text.contains(&lines) && text.starts_with("flush chain inet uflosc allowed\n"), "{text}");
        assert_eq!(names.len(), 1);
        assert_eq!((names[0].name.as_str(), names[0].network.as_str()), ("db", "back"));
        assert_eq!(names[0].asks, key_of("front").unwrap());
        // Nothing here for it, or within one network: nothing.
        for order in [
            allow(machine("web"), machine("elsewhere"), &services),
            allow(network("front"), network("front"), &services),
            allow(machine("web"), machine("x"), &services),
        ] {
            assert_eq!(resolve(&open(&[order]), &machines).unwrap(), resolve(&open(&[]), &machines).unwrap());
        }
        let bad =
            resolve(&open(&[allow(machine("web"), machine("db"), &[Service::Tcp { from: 2, to: 1 }])]), &machines);
        assert!(bad.unwrap().0.text().is_err());
    }

    #[test]
    fn an_address_counts_for_the_machine_that_runs_with_it() {
        // `old` is off, and `web` has its address by now.
        let machines =
            [known("old", &[FRONT], 2, false), known("web", &[FRONT], 2, true), known("db", &[BACK], 3, true)];
        let to_db =
            |from: &str| resolve(&open(&[allow(machine(from), machine("db"), &[POSTGRES])]), &machines).unwrap().0;
        assert!(to_db("old").allowed.is_empty() && !to_db("web").allowed.is_empty());
        // One that is off is still found by name.
        let machines = [known("web", &[FRONT], 2, true), known("db", &[BACK], 3, false)];
        let (firewall, names) =
            resolve(&open(&[allow(machine("web"), machine("db"), &[POSTGRES])]), &machines).unwrap();
        assert!(firewall.allowed.is_empty() && names.len() == 1);
    }

    #[test]
    fn machines_that_share_a_network_do_not_talk_here() {
        let machines =
            [known("web", &[FRONT], 2, true), known("both", &[FRONT, BACK], 4, true), known("db", &[BACK], 3, true)];
        let (firewall, _) =
            resolve(&open(&[allow(network("front"), network("back"), &[POSTGRES])]), &machines).unwrap();
        let text = firewall.text().unwrap();
        let shared = text.find("ip saddr 10.10.0.4 ip daddr { 10.10.1.3 } return").expect("an exception");
        assert!(shared < text.find("{ 10.10.0.2, 10.10.0.4 }").expect("the rule"), "{text}");
        assert!(
            text.contains("ip saddr 10.10.1.3 ip daddr { 10.10.0.4 } return") && !text.contains("saddr 10.10.0.2 ")
        );
    }

    #[test]
    fn in_a_closed_network_only_rules_count() {
        let machines =
            [known("web", &[FRONT], 2, true), known("db", &[BACK, FRONT], 3, true), known("off", &[FRONT], 4, false)];
        let rules = |open: &[&str], allowed: &[Allowed]| {
            let open = open.iter().map(|id| (*id).to_owned()).collect();
            resolve(&Rules { open, allowed: allowed.to_vec() }, &machines).unwrap().0
        };
        let to_db = [allow(machine("web"), machine("db"), &[POSTGRES])];
        // Its address there, although that is not its first network; and its first is not reached from here.
        let text = rules(&["back"], &to_db).text().unwrap();
        assert!(text.contains("ip saddr { 10.10.0.2 } ip daddr { 10.10.0.3 } tcp dport 5432-5432 accept"), "{text}");
        assert!(text.contains("ip saddr 10.10.0.2 ip daddr { 10.10.1.3 } return"), "{text}");
        // In an open one nobody has to be asked.
        assert!(!rules(&["front", "back"], &to_db).text().unwrap().contains("ip daddr { 10.10.0.3 }"));
        // A service for all in it, and only for those that run.
        let all = rules(&[], &[allow(network("front"), network("front"), &[Service::Ping])]);
        assert_eq!(all.allowed.len(), 1);
        assert_eq!(list(&all.allowed[0].1), "10.10.0.2, 10.10.0.3");
        assert!(all.open.is_empty() && all.neighbours.is_empty());
    }
}
