// SPDX-License-Identifier: AGPL-3.0-or-later
//! The link of a host to the others, with WireGuard. The cloud says whom to talk to; the agent writes that down
//! ([`FILE`]) and a unit with the rights for it, `uflosc-link.service`, reads it, and takes nothing that does not parse.
//! The private key is made by that unit and is for root only: neither the agent nor the cloud sees it.
//!
//! The link stays as it is while the agent, the unit or the management layer is started anew.

use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Write},
    net::Ipv4Addr,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
};

use anyhow::{Context, bail};
use uflosc_protocol::{LinkOrders, Peer, Recipe, Wanted, WayProblem};

use crate::{
    book::Doing,
    driver::{Machines, Vm},
    network::{exists, hold, ip},
    units::Units,
    ways,
};

/// The card of the link.
pub const CARD: &str = "uflosc-wg";

/// The port every host listens at, for WireGuard over UDP.
pub const PORT: u16 = 51820;

/// The orders, in the folder of the networks.
pub const FILE: &str = "link";

/// How often a host nobody can reach says something, so that the way back stays open.
const KEEPALIVE_S: u32 = 25;

/// Where the link has its things.
#[derive(Debug, Clone)]
pub struct Link {
    /// The folder with the orders, which the agent writes.
    pub orders: PathBuf,
    /// The folder with the keys: `key` for root only, and `public`.
    pub keys: PathBuf,
}

fn key(text: &str) -> anyhow::Result<&str> {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=');
    if text.len() == 44 && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not a key of WireGuard") }
}

fn endpoint(text: &str) -> anyhow::Result<&str> {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']');
    if !text.is_empty() && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not an address with a port") }
}

/// What `wg syncconf` is given.
fn configuration(private: &str, orders: &LinkOrders) -> anyhow::Result<String> {
    let mut text = format!("[Interface]\nPrivateKey = {}\nListenPort = {PORT}\n", key(private)?);
    for Peer { key: public, endpoint: at, addresses } in &orders.peers {
        let addresses: Vec<String> = addresses.iter().map(|address| format!("{address}/32")).collect();
        text.push_str(&format!("\n[Peer]\nPublicKey = {}\nAllowedIPs = {}\n", key(public)?, addresses.join(", ")));
        if let Some(at) = at {
            text.push_str(&format!("Endpoint = {}\nPersistentKeepalive = {KEEPALIVE_S}\n", endpoint(at)?));
        }
    }
    Ok(text)
}

/// Runs a program with something to read. What it reads may be secret and is not in what is said when it fails.
pub(crate) fn feed(program: &str, arguments: &[&str], text: &str) -> anyhow::Result<String> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().with_context(|| format!("{program} is not installed"))?;
    child.stdin.take().context("standard input")?.write_all(text.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("{program} {}: {}", arguments.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// What the firewall is told: who gets in from outside. Its rules are in `nix/link.nix`.
fn doors(orders: &LinkOrders) -> String {
    let door = |door: &uflosc_protocol::Door| format!("{} . {} . {}", door.from, door.to, door.port);
    let doors: Vec<String> = orders.doors.iter().map(door).collect();
    let mut text = "flush set inet uflosc doors\n".to_owned();
    if !doors.is_empty() {
        text.push_str(&format!("add element inet uflosc doors {{ {} }}\n", doors.join(", ")));
    }
    text
}

/// The addresses in the answer of `ip -json route show`.
fn routes(answer: &str) -> anyhow::Result<BTreeSet<Ipv4Addr>> {
    let routes: Vec<serde_json::Value> = serde_json::from_str(answer).context("the answer of ip")?;
    Ok(routes.iter().filter_map(|route| route["dst"].as_str()?.parse().ok()).collect())
}

impl Link {
    fn file(&self) -> PathBuf {
        self.orders.join(FILE)
    }

    /// The public key of this host; none: it has no link.
    pub fn public(&self) -> Option<String> {
        let text = fs::read_to_string(self.keys.join("public")).ok()?;
        key(text.trim()).ok().map(str::to_owned)
    }

    /// The last orders; none: there were none yet.
    pub fn orders(&self) -> anyhow::Result<Option<LinkOrders>> {
        match fs::read(self.file()) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            read => Ok(Some(serde_json::from_slice(&read?).context("the orders for the link cannot be read")?)),
        }
    }

    /// Takes up orders, if they are new. Returns whether they were.
    pub fn take_up(&self, orders: &LinkOrders, units: &dyn Units) -> anyhow::Result<bool> {
        // Orders that cannot be read are replaced.
        if self.orders().is_ok_and(|before| before.as_ref() == Some(orders)) {
            return Ok(false);
        }
        let before = fs::read(self.file()).ok();
        let old: Option<LinkOrders> = before.as_deref().and_then(|file| serde_json::from_slice(file).ok());
        let (ways, zones) = old.map(|old| (old.ways, old.zones)).unwrap_or_default();
        crate::hypervisor::write(&self.file(), orders)?;
        let take = || {
            units.link()?;
            // Before the web addresses: whoever makes their certificates asks DNS at once.
            if zones != orders.zones {
                units.dns(!orders.zones.is_empty())?;
            }
            if ways != orders.ways {
                units.ways(!orders.ways.is_empty())?;
            }
            anyhow::Ok(())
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

    /// The web addresses of this host that have no certificate, as Caddy says.
    pub fn way_problems(&self) -> Vec<WayProblem> {
        let ways = self.orders().ok().flatten().map(|orders| orders.ways).unwrap_or_default();
        if ways.is_empty() {
            return Vec::new();
        }
        ways::problems(&ways, &fs::read_to_string(ways::LOG).unwrap_or_default())
    }

    fn private(&self) -> anyhow::Result<String> {
        let path = self.keys.join("key");
        match fs::read_to_string(&path) {
            Ok(text) => return Ok(key(text.trim())?.to_owned()),
            // Never made anew because it cannot be read: the others know the old one.
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error).context("the key of the link"),
            Err(_) => {}
        }
        let made = feed("wg", &["genkey"], "")?;
        uflosc_agent::settings::write_private(&path, key(&made)?.as_bytes())?;
        Ok(made)
    }

    /// Makes the keys if there are none, and the link as the orders say. As root.
    pub fn up(&self) -> anyhow::Result<()> {
        let private = self.private()?;
        let public = self.keys.join("public");
        fs::write(&public, feed("wg", &["pubkey"], &private)?)?;
        fs::set_permissions(&public, fs::Permissions::from_mode(0o644))?;
        let Some(orders) = self.orders()? else { return Ok(()) };
        feed("nft", &["-f", "-"], &doors(&orders))?;
        let configuration = configuration(&private, &orders)?;
        if !exists(CARD) {
            ip(&["link", "add", "name", CARD, "type", "wireguard"])?;
        }
        let own = format!("{}/32", orders.address);
        hold(CARD, &own)?;
        ip(&["link", "set", CARD, "mtu", "1420", "up"])?;
        feed("wg", &["syncconf", CARD, "/dev/stdin"], &configuration)?;
        let wanted: BTreeSet<Ipv4Addr> = orders.peers.iter().flat_map(|peer| peer.addresses.iter().copied()).collect();
        let there = routes(&ip(&["-json", "-4", "route", "show", "dev", CARD])?)?;
        for old in there.difference(&wanted) {
            ip(&["route", "del", &format!("{old}/32"), "dev", CARD])?;
        }
        for new in &wanted {
            ip(&["route", "replace", &format!("{new}/32"), "dev", CARD, "src", &orders.address.to_string()])?;
        }
        Ok(())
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

    fn vms(&self) -> anyhow::Result<Vec<Vm>> {
        Ok(Vec::new())
    }

    fn recipes(&self) -> anyhow::Result<Vec<Recipe>> {
        Ok(Vec::new())
    }

    fn create(&self, _: &Wanted, _: &dyn Fn(Doing)) -> anyhow::Result<Vm> {
        bail!("a gateway runs no machines")
    }

    fn resize(&self, _: &Vm, _: &Wanted) -> anyhow::Result<()> {
        bail!("a gateway runs no machines")
    }

    fn start(&self, _: &Vm) -> anyhow::Result<()> {
        bail!("a gateway runs no machines")
    }

    fn stop(&self, _: &Vm) -> anyhow::Result<()> {
        bail!("a gateway runs no machines")
    }

    fn link_key(&self) -> Option<String> {
        self.link.public()
    }

    fn ways(&self) -> Vec<WayProblem> {
        self.link.way_problems()
    }

    fn link(&self, orders: &LinkOrders) -> anyhow::Result<()> {
        self.link.take_up(orders, &*self.units).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    fn none() -> LinkOrders {
        LinkOrders {
            address: [10, 201, 0, 2].into(),
            peers: vec![],
            elsewhere: vec![],
            ways: vec![],
            doors: vec![],
            zones: vec![],
        }
    }

    #[test]
    fn the_firewall_is_told_who_gets_in() {
        assert_eq!(doors(&none()), "flush set inet uflosc doors\n");
        let door = |port| uflosc_protocol::Door { from: [10, 201, 0, 3].into(), to: [10, 10, 0, 2].into(), port };
        let text = doors(&LinkOrders { doors: vec![door(80), door(81)], ..none() });
        assert!(text.ends_with("doors { 10.201.0.3 . 10.10.0.2 . 80, 10.201.0.3 . 10.10.0.2 . 81 }\n"), "{text}");
    }

    #[test]
    fn a_configuration_carries_nothing_else() {
        let peer = Peer {
            key: KEY.into(),
            endpoint: Some("[2001:db8::1]:51820".into()),
            addresses: vec![[10, 201, 0, 3].into(), [10, 10, 0, 2].into()],
        };
        let orders = |peer: Peer| LinkOrders { address: [10, 201, 0, 2].into(), peers: vec![peer], ..none() };
        let text = configuration(KEY, &orders(peer.clone())).unwrap();
        for part in
            ["AllowedIPs = 10.201.0.3/32, 10.10.0.2/32\n", "Endpoint = [2001:db8::1]:51820\nPersistentKeepalive"]
        {
            assert!(text.contains(part), "{part} in {text}");
        }
        let quiet = configuration(KEY, &orders(Peer { endpoint: None, ..peer.clone() })).unwrap();
        assert!(!quiet.contains("Endpoint") && !quiet.contains("Keepalive"));
        for bad in [
            Peer { key: format!("{KEY}\n[Peer]"), ..peer.clone() },
            Peer { endpoint: Some("a:1\nPostUp = x".into()), ..peer },
        ] {
            assert!(configuration(KEY, &orders(bad)).is_err());
        }
    }

    #[test]
    fn routes_are_read() {
        let answer = r#"[{"dst":"10.10.0.2","dev":"uflosc-wg"},{"dst":"default"},{"dst":"10.0.0.0/8"}]"#;
        assert_eq!(routes(answer).unwrap(), BTreeSet::from([[10, 10, 0, 2].into()]));
    }
}
