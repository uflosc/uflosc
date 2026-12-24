// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rules of the plan, on one host. The cloud names machines and networks; the agent finds out which addresses those have
//! here **now** – a machine keeps its cards until it is started anew, whatever the plan says since – and writes that down
//! ([`FILE`]). A unit with the rights for the firewall reads it, `uflosc-guard.service` or on a gateway
//! `uflosc-link.service`: addresses, ports and nothing else. The chains around it are in `nix/link.nix`.
//!
//! What follows from a rule, `Cloud::may` in `uflosc-core` says; this does the same. In a closed network the host stands
//! between the machines (`network.rs`), so it is asked there too. Between hosts both are asked, each about its own machines
//! as they run and about the others as the plan has them. For a machine that links itself to a host, that host is asked.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    net::Ipv4Addr,
    path::Path,
};

use anyhow::bail;
use serde::{Deserialize, Serialize};
use uflosc_core::INSIDE;
use uflosc_protocol::{Placed, Rules, Service, Side};

use crate::{
    hypervisor::{read, write},
    network::{Card, bridge, cards, key_of},
};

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

impl Written {
    /// The rules as they are written down in `folder`; none: the cloud never said any.
    pub fn read(folder: &Path) -> anyhow::Result<Option<Self>> {
        // Whoever does not see the folder must not take a closed network for an open one.
        if !folder.is_dir() {
            bail!("{} is not there", folder.display());
        }
        let file = folder.join(FILE);
        if file.try_exists()? { read(&file).map(Some) } else { Ok(None) }
    }

    /// Writes them down and has the firewall take them up, if there is something new for it. If it does not, what was in
    /// force before stays, so that it is tried again.
    pub fn put(
        &self,
        folder: &Path,
        before: Option<&Self>,
        take_up: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        if before == Some(self) {
            return Ok(());
        }
        let file = folder.join(FILE);
        write(&file, self)?;
        if before.is_some_and(|before| before.firewall == self.firewall) {
            return Ok(());
        }
        take_up().map_err(|error| {
            let _ = match before {
                Some(before) => write(&file, before),
                None => fs::remove_file(&file).map_err(Into::into),
            };
            error.context("the rules between the networks")
        })
    }
}

/// What the firewall lets through from one network to another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Firewall {
    /// The networks whose machines all reach each other, by their keys here. All others are closed.
    pub open: BTreeSet<String>,
    /// Machines that share a network: they talk there, not here.
    pub neighbours: Vec<(Ipv4Addr, BTreeSet<Ipv4Addr>)>,
    /// What may begin.
    pub allowed: Vec<Begins>,
    /// Which networks let their machines out of the cloud; none: all.
    #[serde(default)]
    pub outside: Option<WaysOut>,
}

/// The networks that let their machines out of the cloud, by their keys here. All others let nothing out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaysOut {
    /// Everywhere.
    pub all: BTreeSet<String>,
    /// To addresses of the internet.
    pub internet: BTreeSet<String>,
    /// The addresses of machines in networks that are not their first: nobody leaves by those, or the first would not say
    /// what a machine reaches.
    pub sides: BTreeSet<Ipv4Addr>,
}

/// Machines that may begin to talk to others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begins {
    /// Which way that goes: an address counts only where its machine is.
    pub way: Way,
    /// Any of these.
    pub from: BTreeSet<Ipv4Addr>,
    /// To any of these.
    pub to: BTreeSet<Ipv4Addr>,
    /// With what.
    pub services: Vec<Service>,
}

/// The way of a packet through this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// From a machine here to another one here.
    Within,
    /// From a machine here to one elsewhere.
    Leaving,
    /// From elsewhere to a machine here.
    Coming,
    /// From elsewhere to elsewhere, and one of the two links itself to this host.
    Passing,
}

impl Way {
    /// What the firewall knows it by.
    fn cards(self) -> &'static str {
        match self {
            Way::Within => r#"iifname "un-*" oifname "un-*""#,
            Way::Leaving => r#"iifname "un-*" oifname "uflosc-wg""#,
            Way::Coming => r#"iifname "uflosc-wg" oifname "un-*""#,
            Way::Passing => r#"iifname "uflosc-wg" oifname "uflosc-wg""#,
        }
    }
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

/// Where a machine is, seen from this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// On it.
    Here,
    /// On another one, which asks the rules as well.
    Elsewhere,
    /// Nowhere the rules are asked: it links itself to this host.
    Linked,
}

/// A machine of the plan.
#[derive(Debug, Clone)]
pub struct Known {
    /// Where it is.
    pub place: Place,
    /// Its id in the cloud.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its cards: those it runs with, or had last.
    pub cards: Vec<Card>,
    /// Whether it runs, or is about to. Of one elsewhere nobody here knows, and it is taken to.
    pub runs: bool,
}

impl Known {
    fn elsewhere(placed: &Placed) -> anyhow::Result<Self> {
        let mut all = Vec::new();
        for at in &placed.networks {
            all.extend(cards(std::slice::from_ref(at), &[])?);
        }
        let place = if placed.linked_here { Place::Linked } else { Place::Elsewhere };
        Ok(Known { place, id: placed.id.clone(), name: placed.name.clone(), cards: all, runs: true })
    }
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

/// The addresses of those that run in one of these places.
fn running(side: &[At<'_>], places: &[Place]) -> BTreeSet<Ipv4Addr> {
    let counts = |known: &Known| known.runs && places.contains(&known.place);
    side.iter().filter(|(known, _)| counts(known)).map(|(_, card)| card.address).collect()
}

/// What rules mean on this host, for the machines that are `here` and those the orders say are elsewhere. Only machines that
/// run count for the firewall: the address of another may be somebody else's by now.
pub fn resolve(orders: &Rules, here: &[Known]) -> anyhow::Result<(Firewall, Vec<Across>)> {
    let elsewhere = orders.elsewhere.iter().map(Known::elsewhere).collect::<anyhow::Result<Vec<_>>>()?;
    let machines = || here.iter().chain(&elsewhere);
    let keys = |ids: &[String]| ids.iter().map(|id| key_of(id)).collect::<anyhow::Result<BTreeSet<_>>>();
    let open = keys(&orders.open)?;
    let ways_out = |outside: &uflosc_protocol::Outside| {
        let sides = here.iter().filter(|known| known.runs).flat_map(|known| known.cards.iter().skip(1));
        let sides = sides.map(|card| card.address).collect();
        anyhow::Ok(WaysOut { all: keys(&outside.all)?, internet: keys(&outside.internet)?, sides })
    };
    let outside = orders.outside.as_ref().map(ways_out).transpose()?;
    // Between networks, the first of a machine counts.
    let first: Vec<At<'_>> = machines().filter_map(|known| Some((known, known.cards.first()?))).collect();
    let mut closed: BTreeMap<&str, Vec<At<'_>>> = BTreeMap::new();
    for (known, card) in machines().flat_map(|known| known.cards.iter().map(move |card| (known, card))) {
        if !open.contains(&card.network.key) {
            closed.entry(&card.network.key).or_default().push((known, card));
        }
    }
    let (mut allowed, mut names, mut across) = (Vec::new(), BTreeMap::new(), false);
    for order in &orders.allowed {
        let mut allow = |from: &[At<'_>], to: &[At<'_>]| {
            use Place::{Elsewhere, Here, Linked};
            let ways: [(Way, &[Place], &[Place]); 5] = [
                (Way::Within, &[Here], &[Here]),
                (Way::Leaving, &[Here], &[Elsewhere, Linked]),
                (Way::Coming, &[Elsewhere, Linked], &[Here]),
                (Way::Passing, &[Linked], &[Elsewhere, Linked]),
                (Way::Passing, &[Elsewhere], &[Linked]),
            ];
            let before = allowed.len();
            for (way, first, last) in ways {
                let (from, to) = (running(from, first), running(to, last));
                if !from.is_empty() && !to.is_empty() {
                    allowed.push(Begins { way, from, to, services: order.services.clone() });
                }
            }
            allowed.len() > before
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
        // Elsewhere, others answer for the names.
        if from.iter().all(|(known, _)| known.place != Place::Here) {
            continue;
        }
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
    Ok((Firewall { open, neighbours, allowed, outside }, names.into_iter().map(across).collect()))
}

fn list(addresses: &BTreeSet<Ipv4Addr>) -> String {
    addresses.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

impl Firewall {
    /// Whether the machines of a network reach anything outside the cloud.
    pub fn lets_out(&self, key: &str) -> bool {
        self.outside.as_ref().is_none_or(|ways| ways.all.contains(key) || ways.internet.contains(key))
    }

    /// The chain for what leaves the cloud, or is for this host itself: what returns from it may.
    fn leaves(&self) -> anyhow::Result<String> {
        let mut text = String::from("flush chain inet uflosc leaves\n");
        let Some(WaysOut { all, internet, sides }) = &self.outside else { return Ok(text) };
        let inside = INSIDE.map(|(base, length)| format!("{base}/{length}")).join(", ");
        text.push_str("table inet uflosc {\n  chain leaves {\n");
        if !sides.is_empty() {
            text.push_str(&format!("    ip saddr {{ {} }} drop\n", list(sides)));
        }
        for (keys, where_to) in [(all, String::new()), (internet, format!("ip daddr != {{ {inside} }} "))] {
            for key in keys {
                text.push_str(&format!("    iifname \"{}\" {where_to}return\n", bridge(key)?));
            }
        }
        text.push_str("    drop\n  }\n}\n");
        Ok(text)
    }

    /// What the firewall is told, all at once.
    pub fn text(&self) -> anyhow::Result<String> {
        let mut text = String::from("flush chain inet uflosc allowed\ntable inet uflosc {\n  chain allowed {\n");
        for (address, others) in &self.neighbours {
            text.push_str(&format!("    ip saddr {address} ip daddr {{ {} }} return\n", list(others)));
        }
        for Begins { way, from, to, services } in &self.allowed {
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
                let (way, from, to) = (way.cards(), list(from), list(to));
                text.push_str(&format!("    {way} ip saddr {{ {from} }} ip daddr {{ {to} }} {what}accept\n"));
            }
        }
        text.push_str("  }\n}\n");
        text.push_str(&self.leaves()?);
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use uflosc_protocol::{Allowed, Attached};

    use super::*;

    /// A machine in networks named like their ids, each with its number in `10.10.<network>.<last>`.
    fn known(id: &str, networks: &[(&str, u8)], last: u8, runs: bool) -> Known {
        let at = |(name, third): &(&str, u8)| Attached {
            id: (*name).into(),
            name: (*name).into(),
            cidr: format!("10.10.{third}.0/24"),
            address: [10, 10, *third, last].into(),
        };
        let cards = cards(&networks.iter().map(at).collect::<Vec<_>>(), &[]).unwrap();
        Known { place: Place::Here, id: id.into(), name: id.into(), cards, runs }
    }

    /// The same machine on another host.
    fn placed(id: &str, networks: &[(&str, u8)], last: u8, linked_here: bool) -> Placed {
        let at = |card: Card| Attached {
            id: card.network.name.clone(),
            name: card.network.name,
            cidr: card.network.cidr.to_string(),
            address: card.address,
        };
        let networks = known(id, networks, last, true).cards.into_iter().map(at).collect();
        Placed { id: id.into(), name: id.into(), networks, linked_here }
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
        Rules { open: vec!["front".into(), "back".into()], allowed: allowed.to_vec(), ..Rules::default() }
    }

    const POSTGRES: Service = Service::Tcp { from: 5432, to: 5432 };

    #[test]
    fn a_rule_becomes_addresses_and_names() {
        let machines = [known("web", &[FRONT], 2, true), known("db", &[BACK], 3, true), known("x", &[], 0, true)];
        let services = [POSTGRES, Service::Udp { from: 1, to: 9 }, Service::Ping, Service::All];
        let (firewall, names) =
            resolve(&open(&[allow(machine("web"), network("back"), &services)]), &machines).unwrap();
        let text = firewall.text().unwrap();
        let line = |what: &str| {
            format!(
                "    iifname \"un-*\" oifname \"un-*\" ip saddr {{ 10.10.0.2 }} ip daddr {{ 10.10.1.3 }} {what}accept\n"
            )
        };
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
            resolve(&Rules { open, allowed: allowed.to_vec(), ..Rules::default() }, &machines).unwrap().0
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
        assert_eq!(list(&all.allowed[0].to), "10.10.0.2, 10.10.0.3");
        assert!(all.open.is_empty() && all.neighbours.is_empty());
    }

    #[test]
    fn what_leaves_the_cloud_is_said_by_its_network() {
        let text = |outside| resolve(&Rules { outside, ..open(&[]) }, &[]).unwrap().0.text().unwrap();
        // A cloud that does not say it lets all out, as ever.
        assert!(text(None).ends_with("flush chain inet uflosc leaves\n"));
        let ways = uflosc_protocol::Outside { all: vec!["front".into()], internet: vec!["back".into()] };
        let said = text(Some(ways.clone()));
        let card = |id: &str| bridge(&key_of(id).unwrap()).unwrap();
        assert!(said.contains(&format!("    iifname \"{}\" return\n", card("front"))), "{said}");
        assert!(said.contains(&format!("    iifname \"{}\" ip daddr != {{ 0.0.0.0/8, 10.0.0.0/8, ", card("back"))));
        assert!(said.ends_with("return\n    drop\n  }\n}\n"), "{said}");
        // One in two networks leaves by the first only.
        let both = [known("both", &[FRONT, BACK], 4, true), known("off", &[FRONT, BACK], 5, false)];
        let (firewall, _) = resolve(&Rules { outside: Some(ways), ..open(&[]) }, &both).unwrap();
        assert!(firewall.text().unwrap().contains("  chain leaves {\n    ip saddr { 10.10.1.4 } drop\n"));
        assert!(["front", "back"].iter().all(|id| firewall.lets_out(&key_of(id).unwrap())));
        assert!(!firewall.lets_out(&key_of("other").unwrap()) && Firewall::default().lets_out("any"));
    }

    #[test]
    fn each_host_asks_for_its_own_machines_and_those_linked_to_it() {
        let web = known("web", &[FRONT], 2, true);
        let to_db = |orders: Rules, here: &[Known]| {
            let allowed = vec![allow(machine("web"), machine("db"), &[POSTGRES])];
            resolve(&Rules { allowed, ..orders }, here).unwrap()
        };
        let there = |elsewhere: Vec<Placed>| Rules { elsewhere, ..open(&[]) };
        let ways = |firewall: &Firewall| firewall.allowed.iter().map(|begins| begins.way).collect::<Vec<_>>();
        // Where it begins, with the name of the other, and where it arrives, without.
        let (leaving, names) = to_db(there(vec![placed("db", &[BACK], 3, false)]), std::slice::from_ref(&web));
        assert_eq!((ways(&leaving), names[0].name.as_str()), (vec![Way::Leaving], "db"));
        let text = leaving.text().unwrap();
        assert!(text.contains(r#"oifname "uflosc-wg" ip saddr { 10.10.0.2 } ip daddr { 10.10.1.3 } tcp"#), "{text}");
        let (coming, names) = to_db(there(vec![placed("web", &[FRONT], 2, false)]), &[known("db", &[BACK], 3, true)]);
        assert_eq!((ways(&coming), names.len()), (vec![Way::Coming], 0));
        // What two other hosts have to do with each other is theirs; a machine that is linked here nobody else asks for.
        let both = |web, db| there(vec![placed("db", &[BACK], 3, db), placed("web", &[FRONT], 2, web)]);
        assert!(to_db(both(false, false), &[]).0.allowed.is_empty());
        for (web, db) in [(true, false), (false, true), (true, true)] {
            let (passing, names) = to_db(both(web, db), &[]);
            assert_eq!((ways(&passing), names.len()), (vec![Way::Passing], 0), "{web} {db}");
        }
        // The same in a closed network; and those that share one talk there, wherever they are.
        let orders = Rules { open: vec![], ..there(vec![placed("db", &[BACK, FRONT], 3, false)]) };
        let (firewall, _) = to_db(orders, std::slice::from_ref(&web));
        assert_eq!((firewall.allowed[0].way, list(&firewall.allowed[0].to)), (Way::Leaving, "10.10.0.3".into()));
        let orders = Rules {
            allowed: vec![allow(network("front"), network("back"), &[POSTGRES])],
            ..there(vec![placed("db", &[BACK, FRONT], 3, false)])
        };
        let text = resolve(&orders, &[web]).unwrap().0.text().unwrap();
        assert!(text.contains("ip saddr 10.10.0.2 ip daddr { 10.10.1.3 } return"), "{text}");
    }
}
