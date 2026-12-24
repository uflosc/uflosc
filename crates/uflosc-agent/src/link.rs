// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way of this machine into its networks when no hypervisor has it there, such as in omaflake: a link of its own with
//! WireGuard to one host of the cloud.
//!
//! The agent has no rights for that. It writes down what the cloud says ([`Desk::ask`]); a service that is root
//! ([`serve`], `uflosc-agent link`) looks there, takes nothing that does not parse and nothing but private addresses, and
//! says what came of it. It makes the private key, and nobody else reads it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use kernoid_base::Sha256Hash;
use serde::{Deserialize, Serialize};
use uflosc_protocol::{MachineLink, Peer};

use crate::{
    settings::{marked, write_private},
    wireguard::{MTU, PROBE_EVERY, configuration, feed, private, probe, public, readable},
};

/// Where the service has its key, and says what came of the orders.
pub const FOLDER: &str = "/var/lib/uflosc-machine";

const MAC: bool = cfg!(target_os = "macos");

/// The card on Linux; macOS names its own.
const CARD: &str = "uflosc-wg";

/// What came of the orders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    /// Of which.
    of: Sha256Hash,
    /// Why there is no link.
    problem: Option<String>,
}

/// Where the agent and the service meet.
#[derive(Debug, Clone)]
pub struct Desk {
    /// What the cloud says, written by the agent.
    pub orders: PathBuf,
    /// The folder of the service.
    pub folder: PathBuf,
}

impl Desk {
    /// The desk of the agent whose state is in `state`.
    pub fn new(state: &Path, folder: Option<PathBuf>) -> Self {
        Desk { orders: state.join("link.json"), folder: folder.unwrap_or_else(|| FOLDER.into()) }
    }

    /// The public key of this machine; none: the service is not there.
    pub fn key(&self) -> Option<String> {
        public(&self.folder)
    }

    fn said(&self) -> Option<Said> {
        serde_json::from_slice(&fs::read(self.folder.join("said.json")).ok()?).ok()
    }

    /// Writes down what the cloud says and waits a moment for what comes of it.
    pub async fn ask(&self, link: Option<&MachineLink>) -> anyhow::Result<()> {
        let Some(link) = link else {
            return match fs::remove_file(&self.orders) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
                _ => Ok(()),
            };
        };
        let text = serde_json::to_vec(link)?;
        if fs::read(&self.orders).ok().as_deref() != Some(&text) {
            write_private(&self.orders, &text)?;
        }
        let of = Sha256Hash::of(&text);
        for _ in 0..40 {
            match self.said().filter(|said| said.of == of) {
                Some(Said { problem: Some(problem), .. }) => bail!("the link: {problem}"),
                Some(_) => return Ok(()),
                None => tokio::time::sleep(Duration::from_millis(250)).await,
            }
        }
        bail!("the link: its service does not answer")
    }
}

/// A name as `/etc/hosts` may have it.
fn label(name: &str) -> Option<String> {
    let fits = !name.is_empty() && name.len() <= 63 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (fits && !name.starts_with('-') && !name.eq_ignore_ascii_case("localhost")).then(|| name.to_ascii_lowercase())
}

/// What the card should be like.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shape {
    configuration: String,
    /// The addresses of this machine.
    own: BTreeSet<Ipv4Addr>,
    /// Who is reached through the card, and from which address of this machine.
    routes: BTreeMap<Ipv4Addr, Ipv4Addr>,
    /// The lines for `/etc/hosts`.
    names: Vec<String>,
}

impl Shape {
    fn of(link: &MachineLink, private: &str) -> anyhow::Result<Self> {
        let own: BTreeSet<Ipv4Addr> = link.networks.iter().map(|network| network.address).collect();
        let first = link.networks.first().context("a link into no network")?.address;
        let mut routes: BTreeMap<_, _> = link.gateways.iter().map(|gateway| (*gateway, first)).collect();
        let mut names = Vec::new();
        for network in &link.networks {
            for other in &network.others {
                routes.insert(other.address, network.address);
                let Some(name) = label(&other.name) else { continue };
                let long = label(&network.name).map(|network| format!("{name}.{network}.internal "));
                names.push(format!("{} {}{name}", other.address, long.unwrap_or_default()));
            }
        }
        // Whoever writes the orders must not lead this machine's other traffic here.
        if let Some(address) = own.iter().chain(routes.keys()).find(|address| !address.is_private()) {
            bail!("{address} is not a private address");
        }
        if own.iter().any(|address| routes.contains_key(address)) {
            bail!("another machine has the address of this one");
        }
        let (key, endpoint) = (link.key.clone(), Some(link.endpoint.clone()));
        let peer = Peer { key, endpoint, addresses: routes.keys().copied().collect() };
        Ok(Shape { configuration: configuration(private, None, &[peer])?, own, routes, names })
    }
}

fn run(program: &str, arguments: &[&str]) -> anyhow::Result<String> {
    feed(program, arguments, "")
}

/// The card while it is there. Everything it brings goes with it.
struct Card {
    name: String,
    /// On macOS, WireGuard is a program.
    program: Option<Child>,
    own: BTreeSet<Ipv4Addr>,
    routes: BTreeMap<Ipv4Addr, Ipv4Addr>,
}

impl Card {
    fn new(folder: &Path) -> anyhow::Result<Self> {
        let card = |name: String, program| Card { name, program, own: BTreeSet::new(), routes: BTreeMap::new() };
        if !MAC {
            // One an earlier service left behind.
            let _ = run("ip", &["link", "del", CARD]);
            run("ip", &["link", "add", "name", CARD, "type", "wireguard"])?;
            return Ok(card(CARD.into(), None));
        }
        let named = folder.join("card");
        let _ = fs::remove_file(&named);
        let mut command = Command::new("wireguard-go");
        command.args(["-f", "utun"]).env("WG_TUN_NAME_FILE", &named).stdin(Stdio::null());
        let mut card = card(String::new(), Some(command.spawn().context("wireguard-go is not installed")?));
        for _ in 0..50 {
            let name = fs::read_to_string(&named).unwrap_or_default().trim().to_owned();
            if name.starts_with("utun") && run("wg", &["show", &name]).is_ok() {
                card.name = name;
                return Ok(card);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!("wireguard-go makes no card")
    }

    fn there(&mut self) -> bool {
        match &mut self.program {
            Some(program) => matches!(program.try_wait(), Ok(None)),
            None => run("ip", &["link", "show", "dev", &self.name]).is_ok(),
        }
    }

    fn address(&self, add: bool, address: Ipv4Addr) -> anyhow::Result<()> {
        let (text, card) = (address.to_string(), self.name.as_str());
        match (MAC, add) {
            (true, true) => run("/sbin/ifconfig", &[card, "inet", &text, &text, "netmask", "255.255.255.255", "alias"]),
            (true, false) => run("/sbin/ifconfig", &[card, "inet", &text, "-alias"]),
            (false, add) => {
                run("ip", &["address", if add { "replace" } else { "del" }, &format!("{text}/32"), "dev", card])
            }
        }
        .map(drop)
    }

    fn route(&self, add: bool, to: Ipv4Addr, from: Ipv4Addr) -> anyhow::Result<()> {
        let (to, from, card) = (to.to_string(), from.to_string(), self.name.as_str());
        match (MAC, add) {
            (true, true) => run("/sbin/route", &["-n", "add", "-host", &to, "-interface", card, "-ifa", &from]),
            (true, false) => run("/sbin/route", &["-n", "delete", "-host", &to, "-interface", card]),
            (false, true) => run("ip", &["route", "replace", &format!("{to}/32"), "dev", card, "src", &from]),
            (false, false) => run("ip", &["route", "del", &format!("{to}/32"), "dev", card]),
        }
        .map(drop)
    }

    /// Brings the card to a shape, without an interruption for what stays.
    fn take(&mut self, shape: &Shape) -> anyhow::Result<()> {
        feed("wg", &["syncconf", &self.name, "/dev/stdin"], &shape.configuration)?;
        for (to, from) in self.routes.clone() {
            if shape.routes.get(&to) != Some(&from) {
                self.route(false, to, from)?;
                self.routes.remove(&to);
            }
        }
        for address in self.own.clone().difference(&shape.own) {
            self.address(false, *address)?;
            self.own.remove(address);
        }
        for address in &shape.own {
            if self.own.insert(*address) {
                self.address(true, *address)?;
            }
        }
        match MAC {
            true => run("/sbin/ifconfig", &[&self.name, "mtu", MTU, "up"])?,
            false => run("ip", &["link", "set", &self.name, "mtu", MTU, "up"])?,
        };
        for (to, from) in &shape.routes {
            if self.routes.insert(*to, *from).is_none() {
                self.route(true, *to, *from)?;
            }
        }
        Ok(())
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        match &mut self.program {
            Some(program) => {
                let _ = program.kill();
                let _ = program.wait();
            }
            None => drop(run("ip", &["link", "del", &self.name])),
        }
    }
}

/// Keeps the names of the other machines in a marked part of a file like `/etc/hosts`.
fn write_names(path: &Path, names: &[String]) -> anyhow::Result<()> {
    let before = fs::read_to_string(path)?;
    let after = marked(&before, names);
    if after != before {
        let new = path.with_extension("uflosc-new");
        let _ = fs::remove_file(&new);
        readable(&new, &after)?;
        fs::rename(new, path)?;
    }
    Ok(())
}

/// The service: makes the key, then keeps the link as the orders say. As root, until it is ended.
pub fn serve(desk: &Desk, hosts: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(&desk.folder)?;
    let private = private(&desk.folder)?;
    let mut card: Option<Card> = None;
    // The last orders, and when to try them again if nothing came of them.
    let mut last: Option<(Vec<u8>, Option<Instant>)> = None;
    let mut names: Vec<String> = Vec::new();
    let mut probed = Instant::now();
    loop {
        let orders = match fs::read(&desk.orders) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            read => Some(read?),
        };
        if card.as_mut().is_some_and(|card| !card.there()) {
            (card, last) = (None, None);
        }
        let due = match (&orders, &last) {
            (Some(now), Some((before, again))) => now != before || again.is_some_and(|again| again <= Instant::now()),
            (now, before) => now.is_some() || before.is_some(),
        };
        if due {
            last = None;
            if let Some(orders) = orders {
                let done = (|| {
                    // What is wrong in it is not said: the file may be another one.
                    let link = serde_json::from_slice(&orders).ok().context("the orders cannot be read")?;
                    let shape = Shape::of(&link, &private)?;
                    let mut now = match card.take() {
                        Some(card) => card,
                        None => Card::new(&desk.folder)?,
                    };
                    now.take(&shape)?;
                    (card, names) = (Some(now), shape.names);
                    anyhow::Ok(())
                })();
                let problem = done.err().map(|error| format!("{error:#}"));
                if let Some(problem) = &problem {
                    eprintln!("{problem}");
                    names.clear();
                }
                let again = problem.is_some().then(|| Instant::now() + Duration::from_secs(10));
                let said = Said { of: Sha256Hash::of(&orders), problem };
                last = Some((orders, again));
                readable(&desk.folder.join("said.json"), &serde_json::to_string(&said)?)?;
            } else {
                card = None;
                names.clear();
            }
        }
        // All of them are behind the one host this machine goes to.
        if let Some((to, from)) = card.as_ref().and_then(|card| card.routes.first_key_value())
            && probed.elapsed() >= PROBE_EVERY
        {
            probed = Instant::now();
            // What fails is tried again.
            let _ = probe(*from, *to);
        }
        // Looked at every time: a new version of the system may have written the file anew.
        if let Err(error) = write_names(hosts, &names) {
            eprintln!("the names in {}: {error:#}", hosts.display());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use uflosc_protocol::{MachineNetwork, Neighbour};

    use super::*;

    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    fn link() -> MachineLink {
        let network = |name: &str, third: u8| MachineNetwork {
            name: name.into(),
            address: [10, 10, third, 4].into(),
            others: vec![Neighbour { name: "db".into(), address: [10, 10, third, 2].into() }],
        };
        MachineLink {
            key: KEY.into(),
            endpoint: "203.0.113.7:51820".into(),
            networks: vec![network("inside", 0), network("Two words", 1)],
            gateways: vec![[10, 201, 0, 3].into()],
        }
    }

    #[test]
    fn every_way_leaves_from_the_address_in_its_network() {
        let shape = Shape::of(&link(), KEY).unwrap();
        let ways =
            [([10, 10, 0, 2], [10, 10, 0, 4]), ([10, 10, 1, 2], [10, 10, 1, 4]), ([10, 201, 0, 3], [10, 10, 0, 4])];
        assert_eq!(shape.routes, ways.map(|(to, from)| (to.into(), from.into())).into());
        assert_eq!(shape.names, ["10.10.0.2 db.inside.internal db", "10.10.1.2 db"]);
        assert!(shape.configuration.contains("AllowedIPs = 10.10.0.2/32, 10.10.1.2/32, 10.201.0.3/32\n"));
    }

    #[test]
    fn orders_lead_no_other_traffic_here() {
        let mut out = link();
        out.gateways = vec![[1, 1, 1, 1].into()];
        assert!(Shape::of(&out, KEY).is_err());
        let mut own = link();
        own.networks[0].others[0].address = own.networks[0].address;
        assert!(Shape::of(&own, KEY).is_err());
        let mut name = link();
        name.networks[0].others[0].name = "x\n1.1.1.1 example.org".into();
        name.networks[1].others[0].name = "localhost".into();
        assert!(Shape::of(&name, KEY).unwrap().names.is_empty());
        assert!(Shape::of(&MachineLink { networks: vec![], ..link() }, KEY).is_err());
    }

    #[test]
    fn the_names_have_a_part_of_their_own() {
        let path = std::env::temp_dir().join(format!("uflosc-hosts-{}", std::process::id()));
        fs::write(&path, "127.0.0.1 localhost\n").unwrap();
        write_names(&path, &["10.10.0.2 db".into()]).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("localhost\n# uflosc begin"));
        write_names(&path, &[]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "127.0.0.1 localhost\n");
        fs::remove_file(path).unwrap();
    }
}
