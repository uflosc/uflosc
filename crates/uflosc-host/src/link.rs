// SPDX-License-Identifier: AGPL-3.0-or-later
//! The link of a host to the others, with WireGuard. The cloud says whom to talk to; the agent writes that down
//! ([`FILE`]) and a unit with the rights for it, `uflosc-link.service`, reads it, and takes nothing that does not parse.
//! The private key is made by that unit and is for root only: neither the agent nor the cloud sees it.
//!
//! The link stays as it is while the agent, the unit or the management layer is started anew.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::Arc,
};

use kernoid_runtime::{
    bail,
    error::{Context, Error, Result},
};
use uflosc_agent::wireguard::{self, feed};
use uflosc_core::INSIDE;
use uflosc_protocol::{Certificate, CopyState, LinkOrders, PortProblem, Recipe, Rules, Wanted, WayProblem};

use crate::{
    book::Doing,
    certificates, copies, designer, dns,
    driver::{Machines, Vm},
    network::{exists, hold, ip, nft},
    ports,
    rules::{self, Written},
    units::Units,
    ways,
};

/// The card of the link.
pub const CARD: &str = "uflosc-wg";

/// The port every host listens at, for WireGuard over UDP.
pub const PORT: u16 = 51820;

/// The routes for what leaves through another host, and where their rules stand: before those of the system.
const TABLE: &str = "51820";
const PRIORITY: u32 = 5182;
/// Said to be from the kernel: systemd-networkd takes away what others made when it starts, and never what is from there. Told
/// to leave everything alone (`ManageForeignRoutes=no`), it does not finish where DHCP gives an address with /32.
const KERNEL: [&str; 2] = ["protocol", "kernel"];

/// The orders, in the folder of the networks.
pub const FILE: &str = "link";

/// Where the link has its things.
#[derive(Debug, Clone)]
pub struct Link {
    /// The folder with the orders, which the agent writes.
    pub orders: PathBuf,
    /// The folder with the keys: `key` for root only, and `public`.
    pub keys: PathBuf,
    /// The folder with the secrets for the name server, which the agent writes and that one alone reads.
    pub secrets: PathBuf,
}

/// A network as the firewall takes it.
fn cidr(text: &str) -> Result<&str> {
    let parts =
        text.split_once('/').and_then(|(at, long)| Some((at.parse::<Ipv4Addr>().ok()?, long.parse::<u8>().ok()?)));
    if parts.is_some_and(|(_, long)| long <= 32) { Ok(text) } else { bail!("{text:?} is not a network") }
}

/// What the firewall is told: who gets in from outside, and which machines link themselves to this host. Its rules are
/// in `nix/link.nix`.
fn doors(orders: &LinkOrders) -> Result<String> {
    let door = |door: &uflosc_protocol::Door| format!("{} . {} . {}", door.from, door.to, door.port);
    let networks = orders.networks.iter().map(|network| cidr(network).map(|network| format!("{network} . {network}")));
    let leaving = orders.leaving.iter().flat_map(|leaving| &leaving.machines);
    let near = INSIDE.iter().map(|(base, length)| format!("{base}/{length}")).collect();
    let sets: [(&str, Vec<String>); 6] = [
        ("doors", orders.doors.iter().map(door).collect()),
        ("roaming", orders.roaming.iter().map(ToString::to_string).collect()),
        ("inside", networks.collect::<Result<_>>()?),
        ("near", near),
        ("leaving", leaving.map(ToString::to_string).collect()),
        ("let_out", orders.let_out.iter().map(ToString::to_string).collect()),
    ];
    let mut text = String::new();
    for (set, elements) in sets {
        text.push_str(&format!("flush set inet uflosc {set}\n"));
        if !elements.is_empty() {
            text.push_str(&format!("add element inet uflosc {set} {{ {} }}\n", elements.join(", ")));
        }
    }
    Ok(text)
}

/// Whom to say something: the hosts this one knows the way to, each at its own address, which is its first.
fn probed(orders: &LinkOrders) -> Vec<Ipv4Addr> {
    let known = orders.peers.iter().filter(|peer| peer.endpoint.is_some());
    known.filter_map(|peer| peer.addresses.first().copied()).collect()
}

/// The addresses in the answer of `ip -json route show`.
fn routes(answer: &str) -> Result<BTreeSet<Ipv4Addr>> {
    let routes: Vec<serde_json::Value> = serde_json::from_str(answer).context("the answer of ip")?;
    Ok(routes.iter().filter_map(|route| route["dst"].as_str()?.parse().ok()).collect())
}

/// The rules for leaving through another host in the answer of `ip -details -json rule show`: from where, and who made them.
fn leaving(answer: &str) -> Result<BTreeSet<(Ipv4Addr, String)>> {
    let rules: Vec<serde_json::Value> = serde_json::from_str(answer).context("the answer of ip")?;
    let ours = rules.iter().filter(|rule| rule["priority"].as_u64() == Some(PRIORITY.into()));
    let of =
        |rule: &serde_json::Value| Some((rule["src"].as_str()?.parse().ok()?, rule["protocol"].as_str()?.to_owned()));
    Ok(ours.filter_map(of).collect())
}

/// Sends what these machines say to the internet into the link, whatever way this host has itself. All else goes as before.
/// Where the link is not there, it goes nowhere: others must not see it come from here.
fn lead_out(machines: &BTreeSet<Ipv4Addr>) -> Result<()> {
    if !machines.is_empty() {
        let route = |route: &[&str]| ip(&[&["route", "replace"], route, &["table", TABLE], &KERNEL].concat()).map(drop);
        for (base, length) in INSIDE {
            route(&["throw", &format!("{base}/{length}")])?;
        }
        route(&["unreachable", "default", "metric", "1000"])?;
        route(&["default", "dev", CARD])?;
    }
    let there = leaving(&ip(&["-details", "-json", "-4", "rule", "show"])?)?;
    let wanted = machines.iter().map(|machine| (*machine, KERNEL[1].to_owned())).collect::<BTreeSet<_>>();
    let priority = PRIORITY.to_string();
    let rule = |what: &str, (from, protocol): &(Ipv4Addr, String)| {
        let from = from.to_string();
        ip(&["-4", "rule", what, "from", &from, "lookup", TABLE, "priority", &priority, "protocol", protocol]).map(drop)
    };
    // The new ones first: no machine is without one meanwhile.
    wanted.difference(&there).try_for_each(|new| rule("add", new))?;
    there.difference(&wanted).try_for_each(|old| rule("del", old))
}

impl Link {
    fn file(&self) -> PathBuf {
        self.orders.join(FILE)
    }

    /// The public key of this host; none: it has no link.
    pub fn public(&self) -> Option<String> {
        wireguard::public(&self.keys)
    }

    /// The last orders; none: there were none yet.
    pub fn orders(&self) -> Result<Option<LinkOrders>> {
        match fs::read(self.file()) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            read => Ok(Some(serde_json::from_slice(&read?).context("the orders for the link cannot be read")?)),
        }
    }

    /// Takes up orders, if they are new. Returns whether they were.
    pub fn take_up(&self, orders: &LinkOrders, units: &dyn Units) -> Result<bool> {
        // Orders that cannot be read are replaced.
        if self.orders().is_ok_and(|before| before.as_ref() == Some(orders)) {
            return Ok(false);
        }
        let before = fs::read(self.file()).ok();
        let old: Option<LinkOrders> = before.as_deref().and_then(|file| serde_json::from_slice(file).ok());
        // The link has nothing to do with the zones, which are signed anew every few days, the ports, the redirects, and who is watched.
        let linked = |orders: &LinkOrders| LinkOrders {
            zones: vec![],
            copies: vec![],
            updates: None,
            ports: vec![],
            redirects: vec![],
            changing: None,
            watched: vec![],
            tries: vec![],
            announcements: vec![],
            devices: None,
            ..orders.clone()
        };
        // That there are devices has: this host is where they ask for names. Which ones, its peers say.
        let at = |orders: &LinkOrders| orders.devices.as_ref().map(|devices| devices.names);
        let same = old.as_ref().map(|old| (linked(old), at(old))) == Some((linked(orders), at(orders)));
        let (devices, before_designer) =
            old.as_ref().map(|old| (old.devices.clone(), old.designer.clone())).unwrap_or_default();
        let old = old.map(|old| ((old.ways, old.redirects, old.updates), (old.zones, old.copies), old.ports));
        let ((ways, redirects, updates), zones, ports) = old.unwrap_or_default();
        crate::hypervisor::write(&self.file(), orders)?;
        let take = || {
            if !same {
                units.link()?;
            }
            // Before the web addresses: whoever makes their certificates asks DNS at once.
            if zones.0 != orders.zones || zones.1 != orders.copies {
                units.dns(!orders.zones.is_empty() || !orders.copies.is_empty())?;
            }
            if devices != orders.devices {
                units.names(orders.devices.is_some())?;
            }
            let other = before_designer != orders.designer;
            if ways != orders.ways || redirects != orders.redirects || updates != orders.updates || other {
                units.ways(!ways::names(orders).is_empty() || orders.designer.is_some())?;
            }
            if other && orders.designer.is_some() {
                units.certificate()?;
            }
            if ports != orders.ports {
                units.ports(!orders.ports.is_empty())?;
            }
            Ok::<_, Error>(())
        };
        let taken = take();
        if let Err(error) = taken {
            // So that it is tried again with the next report.
            let _ = match before {
                Some(before) => fs::write(self.file(), before),
                None => fs::remove_file(self.file()),
            };
            return Err(error.context("the link to the other hosts"));
        }
        Ok(true)
    }

    /// Says something to every host this one knows the way to, for as long as the program runs: so the link comes back
    /// soon after one of them started anew ([`wireguard::probe`]).
    pub fn keep(self) {
        std::thread::spawn(move || {
            loop {
                // What fails here is tried again, and the reports say what is wrong with the link.
                let _ = self.probe();
                std::thread::sleep(wireguard::PROBE_EVERY);
            }
        });
    }

    fn probe(&self) -> Result<()> {
        // Without the card it would go to whoever is around this host.
        let Some(orders) = self.orders()?.filter(|_| exists(CARD)) else { return Ok(()) };
        for host in probed(&orders) {
            wireguard::probe(orders.address, host)?;
        }
        Ok(())
    }

    /// The zones of DNS this host answers for with signatures.
    pub fn zones(&self) -> Vec<String> {
        let zones = self.orders().ok().flatten().map(|orders| orders.zones).unwrap_or_default();
        zones.into_iter().filter(|zone| !zone.signed.is_empty()).map(|zone| zone.name).collect()
    }

    /// The serial numbers of these zones.
    pub fn serials(&self) -> BTreeMap<String, u32> {
        let zones = self.orders().ok().flatten().map(|orders| orders.zones).unwrap_or_default();
        zones
            .into_iter()
            .filter_map(|zone| Some((dns::serial(&zone)?, zone.name)))
            .map(|(at, name)| (name, at))
            .collect()
    }

    /// How this host is doing with the zones it fetches from elsewhere.
    pub fn copies(&self) -> Vec<CopyState> {
        let wanted = self.orders().ok().flatten().map(|orders| orders.copies).unwrap_or_default();
        copies::states(&wanted, Path::new(copies::FOLDER))
    }

    /// The file with the keys for fetching zones.
    pub fn secret_file(&self) -> PathBuf {
        self.secrets.join("tsig.conf")
    }

    /// Whether there is a place for them.
    pub fn takes_secrets(&self) -> bool {
        self.secrets.is_dir()
    }

    /// Keeps these keys, and no others.
    pub fn keep_secrets(&self, keys: &[dns::Secret]) -> Result<()> {
        let (file, text) = (self.secret_file(), dns::secrets(keys)?);
        if fs::read_to_string(&file).unwrap_or_default() == text {
            return Ok(());
        }
        // The folder gives it the group of the name server; it is never open to others, not even for a moment.
        let new = file.with_extension("new");
        let _ = fs::remove_file(&new);
        let mut options = fs::OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::mode(options.write(true).create_new(true), 0o640);
        let write = || {
            std::io::Write::write_all(&mut options.open(&new)?, text.as_bytes())?;
            fs::rename(&new, &file)
        };
        write().context("the keys for fetching zones cannot be kept")
    }

    /// The web addresses of this host that have no certificate, as Caddy says.
    pub fn way_problems(&self) -> Vec<WayProblem> {
        let Some(orders) = self.orders().ok().flatten() else { return Vec::new() };
        let designer = orders.designer.as_ref();
        let names: Vec<String> =
            ways::names(&orders).into_iter().chain(designer.map(|designer| designer.name.clone())).collect();
        if names.is_empty() {
            return Vec::new();
        }
        let mut problems = ways::problems(&names, &fs::read_to_string(ways::LOG).unwrap_or_default());
        problems.extend(designer.and_then(|designer| designer::problem(designer, Path::new(designer::RUN))));
        problems
    }

    /// What the name of the designer is to say in DNS now.
    pub fn challenge(&self) -> Option<String> {
        self.orders().ok()??.designer?;
        designer::asked(Path::new(designer::RUN))
    }

    /// The certificates of the web addresses of this host.
    pub fn certificates(&self) -> Vec<Certificate> {
        let Some(orders) = self.orders().ok().flatten() else { return Vec::new() };
        let mut shown = certificates::shown(&ways::names(&orders), Ipv4Addr::LOCALHOST);
        if let Some(designer) = orders.designer {
            shown.extend(certificates::shown(&[designer.name], designer.address));
        }
        shown
    }

    /// The ports of this host it cannot listen at.
    pub fn port_problems(&self) -> Vec<PortProblem> {
        let wanted = self.orders().ok().flatten().map(|orders| orders.ports).unwrap_or_default();
        if wanted.is_empty() { Vec::new() } else { ports::problems(&wanted) }
    }

    /// Makes the keys if there are none, and the link as the orders say. As root.
    pub fn up(&self) -> Result<()> {
        let private = wireguard::private(&self.keys)?;
        let Some(orders) = self.orders()? else { return Ok(()) };
        feed("nft", &["-f", "-"], &doors(&orders)?)?;
        let outside = orders.leaving.as_ref().and_then(|leaving| leaving.through.as_deref());
        let configuration = wireguard::configuration(&private, Some(PORT), &orders.peers, outside)?;
        if !exists(CARD) {
            ip(&["link", "add", "name", CARD, "type", "wireguard"])?;
        }
        let names = orders.devices.iter().map(|devices| devices.names);
        let own = [orders.address].into_iter().chain(names).chain(orders.designer.iter().map(|one| one.address));
        hold(CARD, &own.map(|address| format!("{address}/32")).collect::<Vec<_>>())?;
        ip(&["link", "set", CARD, "mtu", wireguard::MTU, "up"])?;
        feed("wg", &["syncconf", CARD, "/dev/stdin"], &configuration)?;
        let wanted: BTreeSet<Ipv4Addr> = orders.peers.iter().flat_map(|peer| peer.addresses.iter().copied()).collect();
        let there = routes(&ip(&["-json", "-4", "route", "show", "dev", CARD])?)?;
        for old in there.difference(&wanted) {
            ip(&["route", "del", &format!("{old}/32"), "dev", CARD])?;
        }
        for new in &wanted {
            ip(&["route", "replace", &format!("{new}/32"), "dev", CARD, "src", &orders.address.to_string()])?;
        }
        lead_out(&orders.leaving.iter().flat_map(|leaving| leaving.machines.iter().copied()).collect())?;
        // Last: without them, only less is let through. A hypervisor says them again with those of its machines.
        match Written::read(&self.orders)? {
            Some(rules) => nft(&rules.firewall.text()?),
            None => Ok(()),
        }
    }
}

/// A host that runs no machines and only connects the others.
#[derive(Debug, Clone)]
pub struct Gateway {
    /// Its link.
    pub link: Link,
    /// What makes the link.
    pub units: Arc<dyn Units>,
}

impl Machines for Gateway {
    fn describe(&self) -> String {
        format!("uflosc {} as a gateway", env!("CARGO_PKG_VERSION"))
    }

    fn vms(&self) -> Result<Vec<Vm>> {
        Ok(Vec::new())
    }

    fn recipes(&self) -> Result<Vec<Recipe>> {
        Ok(Vec::new())
    }

    fn create(&self, _: &Wanted, _: &dyn Fn(Doing)) -> Result<Vm> {
        bail!("a gateway runs no machines")
    }

    fn resize(&self, _: &Vm, _: &Wanted) -> Result<()> {
        bail!("a gateway runs no machines")
    }

    fn start(&self, _: &Vm) -> Result<()> {
        bail!("a gateway runs no machines")
    }

    fn stop(&self, _: &Vm) -> Result<()> {
        bail!("a gateway runs no machines")
    }

    fn link_key(&self) -> Option<String> {
        self.link.public()
    }

    fn zones(&self) -> Vec<String> {
        self.link.zones()
    }

    fn ways(&self) -> Vec<WayProblem> {
        self.link.way_problems()
    }

    fn certificates(&self) -> Vec<Certificate> {
        self.link.certificates()
    }

    fn ports(&self) -> Vec<PortProblem> {
        self.link.port_problems()
    }

    fn takes_secrets(&self) -> bool {
        self.link.takes_secrets()
    }

    fn secrets(&self, keys: &[dns::Secret]) -> Result<()> {
        self.link.keep_secrets(keys)
    }

    fn serials(&self) -> BTreeMap<String, u32> {
        self.link.serials()
    }

    fn copies(&self) -> Option<Vec<CopyState>> {
        Some(self.link.copies())
    }

    fn link(&self, orders: &LinkOrders) -> Result<()> {
        self.link.take_up(orders, &*self.units).map(drop)
    }

    fn rules(&self, orders: &Rules, _: BTreeMap<String, String>) -> Result<()> {
        // What cannot be read is replaced.
        let before = Written::read(&self.link.orders).unwrap_or_default();
        let (firewall, names) = rules::resolve(orders, &[])?;
        let now = Written { orders: orders.clone(), machines: BTreeMap::new(), firewall, names };
        now.put(&self.link.orders, before.as_ref(), || self.units.link())
    }

    fn ruled(&self) -> Option<Rules> {
        Written::read(&self.link.orders).ok()?.map(|rules| rules.orders)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> LinkOrders {
        LinkOrders {
            address: [10, 201, 0, 2].into(),
            peers: vec![],
            elsewhere: vec![],
            ways: vec![],
            redirects: vec![],
            doors: vec![],
            ports: vec![],
            zones: vec![],
            copies: vec![],
            updates: None,
            changing: None,
            watched: vec![],
            tries: vec![],
            announcements: vec![],
            roaming: vec![],
            networks: vec![],
            leaving: None,
            let_out: vec![],
            devices: None,
            designer: None,
        }
    }

    #[test]
    fn the_firewall_is_told_who_gets_in() {
        assert_eq!(doors(&none()).unwrap().matches("flush set").count(), 6);
        let door = |port| uflosc_protocol::Door { from: [10, 201, 0, 3].into(), to: [10, 10, 0, 2].into(), port };
        let text = doors(&LinkOrders { doors: vec![door(80), door(81)], ..none() }).unwrap();
        assert!(text.contains("doors { 10.201.0.3 . 10.10.0.2 . 80, 10.201.0.3 . 10.10.0.2 . 81 }\n"), "{text}");
        let machine = |network: &str| {
            doors(&LinkOrders { roaming: vec![[10, 10, 0, 4].into()], networks: vec![network.into()], ..none() })
        };
        let text = machine("10.10.0.0/24").unwrap();
        assert!(text.contains("roaming { 10.10.0.4 }\n") && text.contains("inside { 10.10.0.0/24 . 10.10.0.0/24 }\n"));
        assert!(machine("10.10.0.0/24 }\nflush ruleset").is_err() && machine("10.10.0.0/33").is_err());
    }

    #[test]
    fn who_leaves_elsewhere_is_known_at_both_ends() {
        let machine: Ipv4Addr = [10, 10, 0, 2].into();
        let through = Some(uflosc_protocol::Leaving { through: None, machines: vec![machine] });
        let text = doors(&LinkOrders { leaving: through, ..none() }).unwrap();
        assert!(text.contains(" leaving { 10.10.0.2 }\n") && !text.contains("element inet uflosc let_out"), "{text}");
        assert!(text.contains(" near { 0.0.0.0/8, 10.0.0.0/8, "));
        let text = doors(&LinkOrders { let_out: vec![machine], ..none() }).unwrap();
        assert!(text.contains(" let_out { 10.10.0.2 }\n") && !text.contains("element inet uflosc leaving"), "{text}");
        // Only our own rules are ours to take back, also those from before, which networkd took away.
        let said = r#"[{"priority":0,"src":"all","table":"local","protocol":"kernel"},
            {"priority":5182,"src":"10.10.0.2","table":"51820","protocol":"unspec"},
            {"priority":5182,"src":"10.10.0.2","table":"51820","protocol":"kernel"},
            {"priority":9,"src":"10.10.0.3","table":"7","protocol":"kernel"}]"#;
        let ours = ["kernel", "unspec"].map(|protocol| (machine, protocol.to_owned()));
        assert_eq!(super::leaving(said).unwrap(), BTreeSet::from(ours));
    }

    #[test]
    fn a_gateway_keeps_the_rules_for_the_machines_linked_to_it() {
        let folder = std::env::temp_dir().join(format!("uflosc-gateway-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let link = Link { orders: folder.clone(), keys: folder.clone(), secrets: folder.clone() };
        let gateway = Gateway { link, units: Arc::new(crate::hypervisor::tests::Remembered::default()) };
        assert!(gateway.ruled().is_none());
        let placed = |id: &str, third, linked_here| uflosc_protocol::Placed {
            id: id.into(),
            name: id.into(),
            networks: vec![uflosc_protocol::Attached {
                id: format!("n{third}"),
                name: format!("n{third}"),
                cidr: format!("10.10.{third}.0/24"),
                address: [10, 10, third, 2].into(),
            }],
            linked_here,
        };
        let side = |id: &str| uflosc_protocol::Side::Machine { id: id.into() };
        let services = vec![uflosc_protocol::Service::Ping];
        let orders = Rules {
            open: vec![],
            allowed: vec![uflosc_protocol::Allowed { from: side("a"), to: side("b"), services }],
            elsewhere: vec![placed("a", 0, true), placed("b", 1, false)],
            outside: None,
        };
        gateway.rules(&orders, BTreeMap::new()).unwrap();
        assert_eq!(gateway.ruled(), Some(orders));
        assert_eq!(Written::read(&folder).unwrap().unwrap().firewall.allowed.len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn those_this_host_knows_the_way_to_hear_from_it() {
        let peer = |endpoint: Option<&str>, addresses: &[[u8; 4]]| uflosc_protocol::Peer {
            key: String::new(),
            endpoint: endpoint.map(str::to_owned),
            addresses: addresses.iter().map(|address| (*address).into()).collect(),
        };
        let gate = peer(Some("gate.example:51820"), &[[10, 201, 0, 3], [10, 10, 0, 2]]);
        let peers = vec![gate, peer(None, &[[10, 201, 0, 4]]), peer(Some("alone.example:51820"), &[])];
        assert_eq!(probed(&LinkOrders { peers, ..none() }), [Ipv4Addr::new(10, 201, 0, 3)]);
    }

    #[test]
    fn routes_are_read() {
        let answer = r#"[{"dst":"10.10.0.2","dev":"uflosc-wg"},{"dst":"default"},{"dst":"10.0.0.0/8"}]"#;
        assert_eq!(routes(answer).unwrap(), BTreeSet::from([[10, 10, 0, 2].into()]));
    }
}
