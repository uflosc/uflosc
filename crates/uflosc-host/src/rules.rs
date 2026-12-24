// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rules of the plan between networks, on one host. The cloud names machines and networks; the agent finds out which
//! addresses those have here **now** – a machine keeps its cards until it is started anew, whatever the plan says since –
//! and writes that down ([`FILE`]). `uflosc-guard.service` has the rights for the firewall and reads it: addresses, ports
//! and nothing else. The chains around it are in `nix/link.nix`.
//!
//! What follows from a rule, `Cloud::may` in `uflosc-core` says; this does the same. Rules within a network, and to
//! machines on other hosts: OPEN.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
};

use anyhow::bail;
use serde::{Deserialize, Serialize};
use uflosc_protocol::{Allowed, Service, Side};

use crate::network::{Card, key_of};

/// The rules, in the folder of the networks.
pub const FILE: &str = "rules";

/// What is written down.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    /// What the cloud said.
    pub orders: Vec<Allowed>,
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

/// What rules mean for the machines that are here. Only machines that run count for the firewall: the address of
/// another may be somebody else's by now.
pub fn resolve(orders: &[Allowed], machines: &[Known]) -> anyhow::Result<(Firewall, Vec<Across>)> {
    // Between networks, the first of a machine counts.
    let first: Vec<(&Known, &Card)> = machines.iter().filter_map(|known| Some((known, known.cards.first()?))).collect();
    let side = |side: &Side| {
        let key = match side {
            Side::Network { id } => Some(key_of(id)?),
            Side::Machine { .. } => None,
        };
        let is = |(known, card): &&(&Known, &Card)| match side {
            Side::Network { .. } => Some(&card.network.key) == key.as_ref(),
            Side::Machine { id } => known.id == *id,
        };
        anyhow::Ok(first.iter().filter(is).copied().collect::<Vec<_>>())
    };
    let running = |side: &[(&Known, &Card)]| {
        side.iter().filter(|(known, _)| known.runs).map(|(_, card)| card.address).collect::<BTreeSet<_>>()
    };
    let (mut firewall, mut names) = (Firewall::default(), BTreeMap::new());
    for order in orders {
        let (from, to) = (side(&order.from)?, side(&order.to)?);
        let (Some((_, asks)), Some((_, there))) = (from.first(), to.first()) else { continue };
        if asks.network.key == there.network.key {
            continue;
        }
        let (addresses, reached) = (running(&from), running(&to));
        if !addresses.is_empty() && !reached.is_empty() {
            firewall.allowed.push((addresses, reached, order.services.clone()));
        }
        // One that is off keeps its name, unless another has that by now.
        for runs in [true, false] {
            for (known, card) in to.iter().filter(|(known, _)| known.runs == runs) {
                let key = (asks.network.key.clone(), card.network.name.clone(), known.name.clone());
                names.entry(key).or_insert(card.address);
            }
        }
    }
    if !firewall.allowed.is_empty() {
        let shares = |a: &Known, b: &Known| {
            a.cards.iter().any(|card| b.cards.iter().any(|other| other.network.key == card.network.key))
        };
        for (known, card) in first.iter().filter(|(known, _)| known.runs) {
            let meets = |(other, at): &&(&Known, &Card)| {
                other.runs && at.network.key != card.network.key && shares(known, other)
            };
            let others: BTreeSet<_> = first.iter().filter(meets).map(|(_, at)| at.address).collect();
            if !others.is_empty() {
                firewall.neighbours.push((card.address, others));
            }
        }
    }
    let across = |((asks, network, name), address)| Across { asks, network, name, address };
    Ok((firewall, names.into_iter().map(across).collect()))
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
    use uflosc_protocol::Attached;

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

    const POSTGRES: Service = Service::Tcp { from: 5432, to: 5432 };

    #[test]
    fn a_rule_becomes_addresses_and_names() {
        let machines = [known("web", &[FRONT], 2, true), known("db", &[BACK], 3, true), known("x", &[], 0, true)];
        let services = [POSTGRES, Service::Udp { from: 1, to: 9 }, Service::Ping, Service::All];
        let (firewall, names) = resolve(&[allow(machine("web"), network("back"), &services)], &machines).unwrap();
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
            assert_eq!(resolve(&[order], &machines).unwrap(), (Firewall::default(), vec![]));
        }
        let bad = resolve(&[allow(machine("web"), machine("db"), &[Service::Tcp { from: 2, to: 1 }])], &machines);
        assert!(bad.unwrap().0.text().is_err());
    }

    #[test]
    fn an_address_counts_for_the_machine_that_runs_with_it() {
        // `old` is off, and `web` has its address by now.
        let machines =
            [known("old", &[FRONT], 2, false), known("web", &[FRONT], 2, true), known("db", &[BACK], 3, true)];
        let to_db = |from: &str| resolve(&[allow(machine(from), machine("db"), &[POSTGRES])], &machines).unwrap().0;
        assert!(to_db("old").allowed.is_empty() && !to_db("web").allowed.is_empty());
        // One that is off is still found by name.
        let machines = [known("web", &[FRONT], 2, true), known("db", &[BACK], 3, false)];
        let (firewall, names) = resolve(&[allow(machine("web"), machine("db"), &[POSTGRES])], &machines).unwrap();
        assert!(firewall.allowed.is_empty() && names.len() == 1);
    }

    #[test]
    fn machines_that_share_a_network_do_not_talk_here() {
        let machines =
            [known("web", &[FRONT], 2, true), known("both", &[FRONT, BACK], 4, true), known("db", &[BACK], 3, true)];
        let (firewall, _) = resolve(&[allow(network("front"), network("back"), &[POSTGRES])], &machines).unwrap();
        let text = firewall.text().unwrap();
        let shared = text.find("ip saddr 10.10.0.4 ip daddr { 10.10.1.3 } return").expect("an exception");
        assert!(shared < text.find("{ 10.10.0.2, 10.10.0.4 }").expect("the rule"), "{text}");
        assert!(
            text.contains("ip saddr 10.10.1.3 ip daddr { 10.10.0.4 } return") && !text.contains("saddr 10.10.0.2 ")
        );
    }
}
