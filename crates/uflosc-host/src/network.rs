// SPDX-License-Identifier: AGPL-3.0-or-later
//! The networks of the plan on a hypervisor. Each is a bridge of its own with a dnsmasq that gives every machine the
//! address of the plan and knows it by name: `web.inside.internal`. The firewall keeps the networks apart
//! (`nix/hypervisor.nix`). A network reaches as far as its host: the way between hosts is OPEN.
//!
//! The agent has no rights over the network. It writes down what a network is like ([`Served`]); units with those rights
//! read it, and take nothing that does not parse.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
    path::Path,
    process::Command,
};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uflosc_core::Cidr;
use uflosc_protocol::Attached;

use crate::rules::Across;

/// The bridge for machines without a network: they reach the outside, and no other machine.
pub const ALONE: &str = "uflosc0";

/// The most networks a machine can be in: a card's name has one digit for it.
pub const CARDS_MAX: usize = 10;

/// A network, as its host knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    /// Its id, made from the cloud's: that one is any text, and this becomes the name of a unit and of a file.
    pub key: String,
    /// Its name, part of the names of its machines.
    pub name: String,
    /// Its addresses.
    pub cidr: Cidr,
}

/// A machine's card in a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// The network.
    pub network: Network,
    /// Its address there.
    pub address: Ipv4Addr,
    /// The address of the card.
    pub mac: String,
}

/// A machine as its network knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Its name.
    pub name: String,
    /// Its address.
    pub address: Ipv4Addr,
    /// The address of its card.
    pub mac: String,
    /// Whether it reaches the outside through this network: the first of its networks.
    pub way_out: bool,
}

/// A machine in the network on another host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Far {
    /// Its name.
    pub name: String,
    /// Its address.
    pub address: Ipv4Addr,
}

/// What a network is run with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Served {
    /// The network.
    pub network: Network,
    /// Its machines on this host.
    pub members: Vec<Member>,
    /// Those on other hosts: this one answers for them and passes on what is for them.
    #[serde(default)]
    pub far: Vec<Far>,
    /// Those in other networks that a rule lets some machine in this one reach, by name too.
    #[serde(default)]
    pub across: Vec<Across>,
    /// Whether it lets nothing out of the cloud: then names from outside are not looked up either.
    #[serde(default)]
    pub shut: bool,
}

/// A name goes to QEMU and dnsmasq, where a comma begins another option: only what a label of DNS may have.
pub fn label(name: &str) -> anyhow::Result<&str> {
    let fits = !name.is_empty() && name.len() <= 63 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if fits && !name.starts_with('-') { Ok(name) } else { bail!("{name:?} is not a name for a machine or a network") }
}

/// An id made here is of hexadecimal digits only, and long enough to name a card.
pub fn hex(id: &str) -> anyhow::Result<&str> {
    let fits = id.len() >= 12 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    if fits { Ok(id) } else { bail!("{id:?} is not an id") }
}

fn mac(text: &str) -> anyhow::Result<&str> {
    let pair = |pair: &str| pair.len() == 2 && pair.bytes().all(|byte| byte.is_ascii_hexdigit());
    if text.split(':').count() == 6 && text.split(':').all(pair) {
        Ok(text)
    } else {
        bail!("{text:?} is no address of a card")
    }
}

/// An address for a new card: locally administered, and random.
pub fn new_mac() -> String {
    format!("02:{}", kernoid_base::random::<5>().map(|byte| format!("{byte:02x}")).join(":"))
}

/// The id a network of the cloud has here.
pub fn key_of(id: &str) -> anyhow::Result<String> {
    let hash = kernoid_base::Sha256Hash::of(id.as_bytes()).to_string();
    Ok(hash.rsplit(':').next().and_then(|hash| hash.get(..32)).context("a hash")?.to_owned())
}

/// The bridge of a network. Fifteen characters are the most a name may have, here and for cards.
pub fn bridge(key: &str) -> anyhow::Result<String> {
    Ok(format!("un-{}", &hex(key)?[..12]))
}

/// The address of a bridge's card: the same whenever it is made.
fn bridge_mac(key: &str) -> anyhow::Result<String> {
    let key = &hex(key)?[..10];
    Ok(format!("02:{}", [0, 2, 4, 6, 8].map(|at| &key[at..at + 2]).join(":")))
}

/// The host's end of a machine's card.
pub fn tap(id: &str, at: usize) -> anyhow::Result<String> {
    let id = &hex(id)?[..12];
    match at {
        0 => Ok(format!("vm-{id}")),
        1..CARDS_MAX => Ok(format!("v{at}-{id}")),
        _ => bail!("a machine can be in {CARDS_MAX} networks at most"),
    }
}

/// The cards for the networks a machine should be in. One it was in already keeps its card's address.
pub fn cards(wanted: &[Attached], before: &[Card]) -> anyhow::Result<Vec<Card>> {
    if wanted.len() > CARDS_MAX {
        bail!("a machine can be in {CARDS_MAX} networks at most");
    }
    let card = |at: &Attached| {
        let key = key_of(&at.id)?;
        let cidr: Cidr = at.cidr.parse()?;
        if !cidr.usable(at.address) {
            bail!("{} is no address for a machine in {cidr}", at.address);
        }
        let mac = before.iter().find(|card| card.network.key == key).map_or_else(new_mac, |card| card.mac.clone());
        Ok(Card { network: Network { key, name: label(&at.name)?.to_owned(), cidr }, address: at.address, mac })
    };
    wanted.iter().map(card).collect()
}

impl Served {
    /// What dnsmasq is started with.
    pub fn arguments(&self) -> anyhow::Result<Vec<String>> {
        let Network { key, name, cidr } = &self.network;
        let domain = format!("{}.internal", label(name)?);
        let mut all: Vec<String> = [
            "--keep-in-foreground",
            "--conf-file=/dev/null",
            "--log-facility=-",
            "--pid-file=",
            "--bind-interfaces",
            "--except-interface=lo",
            // The names of the host are not for its machines, and theirs not for the servers of the outside.
            "--no-hosts",
            "--domain-needed",
            "--bogus-priv",
            // Every address is fixed, so nothing has to be remembered.
            "--dhcp-authoritative",
            "--leasefile-ro",
            "--dhcp-ignore=tag:!known",
            // One way out is enough: the first network's.
            "--dhcp-option=tag:side,option:router",
        ]
        .map(String::from)
        .into();
        all.push(format!("--interface={}", bridge(key)?));
        all.push(format!("--domain={domain}"));
        all.push(format!("--local=/{domain}/"));
        all.push(format!("--dhcp-range={},static,{},1h", cidr.base(), cidr.mask()));
        for Member { name, address, mac: card, way_out } in &self.members {
            let (name, card) = (label(name)?, mac(card)?);
            let side = if *way_out { "" } else { ",set:side" };
            all.push(format!("--dhcp-host={card}{side},{address},{name}"));
            all.push(format!("--host-record={name}.{domain},{address}"));
        }
        for Far { name, address } in &self.far {
            all.push(format!("--host-record={}.{domain},{address}", label(name)?));
        }
        let others =
            self.across.iter().map(|across| label(&across.network)).collect::<anyhow::Result<BTreeSet<_>>>()?;
        // Whoever is not in there is not looked for outside.
        all.extend(others.iter().map(|network| format!("--local=/{network}.internal/")));
        for Across { network, name, address, .. } in &self.across {
            all.push(format!("--host-record={}.{network}.internal,{address}", label(name)?));
        }
        if self.shut {
            // A question is a way out too.
            all.push("--no-resolv".into());
        }
        Ok(all)
    }
}

pub(crate) fn ip(arguments: &[&str]) -> anyhow::Result<String> {
    let output = Command::new("ip").args(arguments).output().context("ip is not installed")?;
    if !output.status.success() {
        bail!("ip {}: {}", arguments.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The IPv4 addresses in the answer of `ip -json -4 address show`, with the length of their network and their card.
pub(crate) fn addresses(answer: &str) -> anyhow::Result<Vec<(String, Ipv4Addr, u8)>> {
    let cards: Vec<Value> = serde_json::from_str(answer).context("the answer of ip")?;
    let mut all = Vec::new();
    for card in &cards {
        for info in card["addr_info"].as_array().into_iter().flatten() {
            let address = info["local"].as_str().and_then(|text| text.parse().ok());
            let length = info["prefixlen"].as_u64().and_then(|length| u8::try_from(length).ok());
            if let (Some(name), Some(address), Some(length)) = (card["ifname"].as_str(), address, length) {
                all.push((name.to_owned(), address, length));
            }
        }
    }
    Ok(all)
}

/// Refuses a network whose addresses the host uses itself: it would lose the way to them.
pub fn check_free(network: &Network) -> anyhow::Result<()> {
    let own = bridge(&network.key)?;
    let all = addresses(&ip(&["-json", "-4", "address", "show"])?)?;
    match all.iter().find(|(card, address, length)| *card != own && network.cidr.touches(*address, *length)) {
        Some((card, address, length)) => bail!(
            "the network {} cannot have the addresses {}: its host uses {address}/{length} on {card}",
            network.name,
            network.cidr
        ),
        None => Ok(()),
    }
}

/// Gives a card this one address of IPv4, and no other. One that is there stays, with the routes that need it.
pub(crate) fn hold(card: &str, wanted: &str) -> anyhow::Result<()> {
    for (_, address, length) in addresses(&ip(&["-json", "-4", "address", "show", "dev", card])?)? {
        let old = format!("{address}/{length}");
        if old != wanted {
            ip(&["address", "del", &old, "dev", card])?;
        }
    }
    ip(&["address", "replace", wanted, "dev", card]).map(drop)
}

pub(crate) fn exists(card: &str) -> bool {
    Path::new("/sys/class/net").join(card).exists()
}

/// The addresses in the answer of `ip -json neigh show proxy`.
fn answered(answer: &str) -> anyhow::Result<BTreeSet<Ipv4Addr>> {
    let all: Vec<Value> = if answer.trim().is_empty() { Vec::new() } else { serde_json::from_str(answer)? };
    Ok(all.iter().filter_map(|one| one["dst"].as_str()?.parse().ok()).collect())
}

/// Tells the firewall which addresses belong to which bridge: it lets machines of a network reach each other over the link
/// to other hosts, and nobody else. Closed ones are not in there. All at once, so that nothing old stays.
fn register(networks: &[Network], closed: &BTreeSet<String>) -> anyhow::Result<()> {
    let mut text = String::from("flush set inet uflosc here\n");
    for network in networks.iter().filter(|network| !closed.contains(&network.key)) {
        let bridge = bridge(&network.key)?;
        text.push_str(&format!("add element inet uflosc here {{ \"{bridge}\" . {} }}\n", network.cidr));
    }
    nft(&text)
}

/// What a bridge does with what its machines send each other.
fn set(bridge: &str, what: &str, value: &str) -> anyhow::Result<()> {
    std::fs::write(format!("/proc/sys/net/ipv4/conf/{bridge}/{what}"), value)
        .with_context(|| format!("{bridge}: {what}"))
}

/// In a closed network the host answers for every machine and passes on what the firewall lets through.
fn stand_between(bridge: &str, closed: bool) -> anyhow::Result<()> {
    // It would tell them the direct way, which is none.
    set(bridge, "send_redirects", "0")?;
    set(bridge, "proxy_arp_pvlan", if closed { "1" } else { "0" })
}

/// The address of a bridge's own card. That of one from before may change with the machines on it; from now on it stays.
fn own_card(bridge: &str) -> anyhow::Result<String> {
    let read = |what: &str| std::fs::read_to_string(format!("/sys/class/net/{bridge}/{what}")).context("a bridge");
    let card = mac(read("address")?.trim())?.to_owned();
    // 3: somebody set it.
    if read("addr_assign_type")?.trim() != "3" {
        ip(&["link", "set", "dev", bridge, "address", &card])?;
    }
    Ok(card)
}

/// Keeps a card from all others on its bridge but the host.
fn isolate(tap: &str, on: bool) -> anyhow::Result<()> {
    ip(&["link", "set", "dev", tap, "type", "bridge_slave", "isolated", if on { "on" } else { "off" }]).map(drop)
}

/// Makes the bridge of a network, or brings it to what the network is now. Machines on it stay on it. `all` are the
/// networks of this host, and `closed` those whose machines need rules to reach each other. As root.
pub fn up(served: &Served, all: &[Network], closed: &BTreeSet<String>) -> anyhow::Result<()> {
    let network = &served.network;
    check_free(network)?;
    let bridge = bridge(&network.key)?;
    if !exists(&bridge) {
        // With an address of its own from the start: udev gives one to a bridge that has none, a moment later.
        ip(&["link", "add", "name", &bridge, "address", &bridge_mac(&network.key)?, "type", "bridge"])?;
    }
    // Only what the plan says: no addresses of IPv6 that nobody gave.
    let _ = std::fs::write(format!("/proc/sys/net/ipv6/conf/{bridge}/disable_ipv6"), "1");
    let wanted = format!("{}/{}", network.cidr.gateway(), network.cidr.length());
    own_card(&bridge)?;
    hold(&bridge, &wanted)?;
    stand_between(&bridge, closed.contains(&network.key))?;
    ip(&["link", "set", &bridge, "up"])?;
    // Answers for machines on other hosts at once; Linux would wait up to a second.
    std::fs::write(format!("/proc/sys/net/ipv4/neigh/{bridge}/proxy_delay"), "0")?;
    let wanted: BTreeSet<Ipv4Addr> = served.far.iter().map(|far| far.address).collect();
    let there = answered(&ip(&["-json", "neigh", "show", "proxy", "dev", &bridge])?)?;
    for old in there.difference(&wanted) {
        ip(&["neigh", "del", "proxy", &old.to_string(), "dev", &bridge])?;
    }
    for new in &wanted {
        ip(&["neigh", "replace", "proxy", &new.to_string(), "dev", &bridge])?;
    }
    register(all, closed)
}

/// Removes the bridge of a network, unless a machine is still on it. As root.
pub fn down(key: &str) -> anyhow::Result<()> {
    let bridge = bridge(key)?;
    let used = std::fs::read_dir(format!("/sys/class/net/{bridge}/brif")).is_ok_and(|mut ports| ports.next().is_some());
    if exists(&bridge) && !used { ip(&["link", "del", &bridge]).map(drop) } else { Ok(()) }
}

/// The rules on the bridges: a card nobody told the firewall about gets nothing through. Written as a whole each time; the
/// cards that are there stay.
const GUARD: &str = r#"table bridge uflosc {
  map cards { type ifname : verdict; }
  chain check { }
  chain sent { type filter hook prerouting priority dstnat; policy accept; }
}
flush chain bridge uflosc check
flush chain bridge uflosc sent
table bridge uflosc {
  chain check {
    iifname vmap @cards
    meta ibrname "un-*" drop
    meta ibrname "uflosc0" drop
  }
  chain sent { jump check; }
}
"#;

/// The rules for the cards of a machine: each sends with its own addresses only, so that no machine passes for another.
/// `alone` is the address of its card while it is in no network. Its address of IPv4 there comes from a server that does
/// not say it, and other machines do not hear it: only the card's is checked.
///
/// In a closed network, by its key in `closed` with the address of the bridge's card, all goes to the host, also what is for
/// a card the machine remembers from before.
fn guarded(id: &str, cards: &[Card], alone: &str, closed: &BTreeMap<String, String>) -> anyhow::Result<String> {
    let mut text = String::new();
    let mut guard = |at: usize, card: &str, address: Option<Ipv4Addr>, host: Option<&String>| {
        let (tap, card) = (tap(id, at)?, mac(card)?);
        let turned = match host {
            Some(host) => format!(
                "ip saddr {} meta pkttype other ether daddr set {} meta pkttype set host accept\n    ",
                address.context("a network without an address")?,
                self::mac(host)?
            ),
            None => String::new(),
        };
        let rules = match address {
            None => format!("ether saddr != {card} drop\n    arp saddr ether != {card} drop\n    accept"),
            Some(address) => format!(
                "ether saddr != {card} drop
    arp saddr ether != {card} drop
    arp saddr ip {{ 0.0.0.0, {address} }} accept
    {turned}ip saddr {address} accept
    ip saddr 0.0.0.0 ip daddr 255.255.255.255 udp sport 68 udp dport 67 accept
    drop"
            ),
        };
        text.push_str(&format!(
            "add chain bridge uflosc {tap}\nflush chain bridge uflosc {tap}\n\
             table bridge uflosc {{\n  chain {tap} {{\n    {rules}\n  }}\n}}\n\
             add element bridge uflosc cards {{ \"{tap}\" : goto {tap} }}\n"
        ));
        anyhow::Ok(())
    };
    if cards.is_empty() {
        guard(0, alone, None, None)?;
    }
    for (at, card) in cards.iter().enumerate() {
        guard(at, &card.mac, Some(card.address), closed.get(&card.network.key))?;
    }
    Ok(text)
}

/// Tells a bridge which card is at this port, for good. It would learn that from what a machine sends, also from frames to
/// the bridge itself, which the firewall never sees.
fn pin(tap: &str, card: &str) -> anyhow::Result<()> {
    ip(&["link", "set", "dev", tap, "type", "bridge_slave", "learning", "off"])?;
    let arguments = ["fdb", "replace", mac(card)?, "dev", tap, "master", "static"];
    uflosc_agent::wireguard::feed("bridge", &arguments, "").map(drop)
}

/// Pins all cards of a machine.
fn pin_all(id: &str, cards: &[Card], alone: &str) -> anyhow::Result<()> {
    if cards.is_empty() {
        return pin(&tap(id, 0)?, alone);
    }
    cards.iter().enumerate().try_for_each(|(at, card)| pin(&tap(id, at)?, &card.mac))
}

pub(crate) fn nft(text: &str) -> anyhow::Result<()> {
    uflosc_agent::wireguard::feed("nft", &["-f", "-"], text).map(drop)
}

/// Tells the firewall about the cards of all `machines` that run – after a start of the host, there are none, or when
/// uflosc is replaced while they run – and which of their `networks` are `closed`. One whose rules cannot be made does not
/// keep the others. As root.
///
/// The order lets nobody through who should not be, and holds up nobody who may: first the host is ready to stand between
/// them, then all goes through it, then the direct way closes. Opening is the other way round.
pub fn guard(
    machines: &[(String, Vec<Card>, String)],
    networks: &[Network],
    closed: &BTreeSet<String>,
) -> anyhow::Result<()> {
    let hosts = hosts(closed)?;
    for key in hosts.keys() {
        stand_between(&bridge(key)?, true)?;
    }
    let mut text = String::from(GUARD);
    for (id, cards, alone) in machines {
        if !exists(&tap(id, 0)?) {
            continue;
        }
        match guarded(id, cards, alone, &hosts) {
            Ok(rules) => text.push_str(&rules),
            Err(error) => eprintln!("{id}: {error:#}"),
        }
        if let Err(error) = pin_all(id, cards, alone) {
            eprintln!("{id}: {error:#}");
        }
    }
    nft(&text)?;
    register(networks, closed)?;
    for (id, cards, _) in machines {
        for (at, card) in cards.iter().enumerate() {
            let tap = tap(id, at)?;
            if exists(&tap) {
                isolate(&tap, closed.contains(&card.network.key))?;
            }
        }
    }
    for network in networks.iter().filter(|network| !closed.contains(&network.key)) {
        let bridge = bridge(&network.key)?;
        if exists(&bridge) {
            stand_between(&bridge, false)?;
        }
    }
    Ok(())
}

/// The addresses of the bridges' own cards, for those of these networks that run.
fn hosts(closed: &BTreeSet<String>) -> anyhow::Result<BTreeMap<String, String>> {
    let mut hosts = BTreeMap::new();
    for key in closed {
        let bridge = bridge(key)?;
        if exists(&bridge) {
            hosts.insert(key.clone(), own_card(&bridge)?);
        }
    }
    Ok(hosts)
}

/// Makes a machine's cards, for QEMU as `user`. `alone` is the address of its card if it is in no network. In
/// the `closed` networks it reaches the host only. As root.
pub fn plug(id: &str, cards: &[Card], alone: &str, user: &str, closed: &BTreeSet<String>) -> anyhow::Result<()> {
    unplug(id)?;
    // Before there is a card: it never sends unchecked.
    nft(&format!("{GUARD}{}", guarded(id, cards, alone, &hosts(closed)?)?))?;
    let bridges = match cards {
        [] => vec![ALONE.to_owned()],
        cards => cards.iter().map(|card| bridge(&card.network.key)).collect::<anyhow::Result<_>>()?,
    };
    for (at, bridge) in bridges.iter().enumerate() {
        if !exists(bridge) {
            bail!("the network of the machine does not run");
        }
        let tap = tap(id, at)?;
        ip(&["tuntap", "add", "dev", &tap, "mode", "tap", "user", user])?;
        ip(&["link", "set", &tap, "master", bridge])?;
        isolate(&tap, cards.get(at).is_none_or(|card| closed.contains(&card.network.key)))?;
        pin(&tap, cards.get(at).map_or(alone, |card| &card.mac))?;
        ip(&["link", "set", &tap, "up"])?;
    }
    Ok(())
}

/// Removes a machine's cards. As root.
pub fn unplug(id: &str) -> anyhow::Result<()> {
    for at in 0..CARDS_MAX {
        let tap = tap(id, at)?;
        if exists(&tap) {
            ip(&["link", "del", &tap])?;
        }
    }
    // Adding first makes removing work whether they were there or not.
    let mut text = String::from("table bridge uflosc {\n  map cards { type ifname : verdict; }\n}\n");
    for at in 0..CARDS_MAX {
        let tap = tap(id, at)?;
        text.push_str(&format!(
            "add chain bridge uflosc {tap}\nadd element bridge uflosc cards {{ \"{tap}\" : goto {tap} }}\n\
             delete element bridge uflosc cards {{ \"{tap}\" : goto {tap} }}\n\
             flush chain bridge uflosc {tap}\ndelete chain bridge uflosc {tap}\n"
        ));
    }
    nft(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef";

    fn attached(id: &str, name: &str, cidr: &str, address: [u8; 4]) -> Attached {
        Attached { id: id.into(), name: name.into(), cidr: cidr.into(), address: address.into() }
    }

    #[test]
    fn names_fit_and_carry_no_options() {
        assert_eq!(label("web-1").unwrap(), "web-1");
        for bad in ["", "web,readonly=on", "a b", "../x", "-x", &"a".repeat(64)] {
            assert!(label(bad).is_err(), "{bad}");
        }
        assert_eq!(tap(ID, 0).unwrap(), "vm-0123456789ab");
        assert_eq!((tap(ID, 9).unwrap().len(), bridge(ID).unwrap().len()), (15, 15));
        assert!(tap(ID, CARDS_MAX).is_err() && tap("0a", 0).is_err() && bridge("../0123456789ab").is_err());
        assert_eq!(bridge_mac(ID).unwrap(), "02:01:23:45:67:89");
        assert!(mac(&new_mac()).is_ok() && mac("02:00:00:00:00:0,").is_err());
    }

    #[test]
    fn a_card_keeps_its_address_and_the_plan_is_checked() {
        let inside = attached("any text, even ../", "inside", "10.10.0.0/24", [10, 10, 0, 2]);
        let before = cards(std::slice::from_ref(&inside), &[]).unwrap();
        let after = cards(&[attached("b", "db", "10.10.1.0/24", [10, 10, 1, 2]), inside.clone()], &before).unwrap();
        assert_eq!(after[1], before[0]);
        assert_ne!(after[0].network.key, after[1].network.key);
        for bad in [
            attached("a", "a,b", "10.10.0.0/24", [10, 10, 0, 2]),
            attached("a", "a", "8.8.8.0/24", [8, 8, 8, 8]),
            attached("a", "a", "10.10.0.0/24", [10, 10, 0, 1]),
        ] {
            assert!(cards(std::slice::from_ref(&bad), &[]).is_err(), "{bad:?}");
        }
        assert!(cards(&vec![inside; CARDS_MAX + 1], &[]).is_err());
    }

    #[test]
    fn a_machine_sends_with_its_own_addresses_only() {
        let cards = cards(
            &[
                attached("a", "inside", "10.10.0.0/24", [10, 10, 0, 2]),
                attached("b", "back", "10.10.1.0/24", [10, 10, 1, 3]),
            ],
            &[],
        )
        .unwrap();
        let open = BTreeMap::new();
        let rules = guarded(ID, &cards, "02:00:00:00:00:01", &open).unwrap();
        for part in [
            &format!("ether saddr != {} drop", cards[0].mac),
            &format!("arp saddr ether != {} drop", cards[1].mac),
            "arp saddr ip { 0.0.0.0, 10.10.0.2 } accept",
            "ip saddr 10.10.1.3 accept",
            r#"{ "v1-0123456789ab" : goto v1-0123456789ab }"#,
        ] {
            assert!(rules.contains(part), "{part} in {rules}");
        }
        assert!(!rules.contains("02:00:00:00:00:01") && !rules.contains("daddr set"));
        // In a closed network all goes to the host, and only there; still from its own addresses only.
        let closed = BTreeMap::from([(cards[1].network.key.clone(), "02:00:00:00:00:09".to_owned())]);
        let rules = guarded(ID, &cards, "02:00:00:00:00:01", &closed).unwrap();
        let turned =
            "ip saddr 10.10.1.3 meta pkttype other ether daddr set 02:00:00:00:00:09 meta pkttype set host accept";
        assert_eq!(rules.matches("daddr set").count(), 1);
        assert!(rules.find("ether saddr !=").unwrap() < rules.find(turned).unwrap(), "{rules}");
        let alone = guarded(ID, &[], "02:00:00:00:00:01", &open).unwrap();
        assert!(alone.contains("ether saddr != 02:00:00:00:00:01 drop") && !alone.contains("ip saddr"));
        assert!(guarded(ID, &[], "02:00:00:00:00:01 accept", &open).is_err());
    }

    #[test]
    fn dnsmasq_knows_every_machine() {
        let network = cards(&[attached("a", "inside", "10.10.0.0/24", [10, 10, 0, 2])], &[]).unwrap().remove(0).network;
        let member = |name: &str, last, way_out| Member {
            name: name.into(),
            address: [10, 10, 0, last].into(),
            mac: "02:00:00:00:00:01".into(),
            way_out,
        };
        let far = vec![Far { name: "far".into(), address: [10, 10, 0, 4].into() }];
        let across =
            vec![Across { asks: "k".into(), network: "back".into(), name: "x".into(), address: [10, 10, 1, 9].into() }];
        let served =
            Served { network, members: vec![member("web", 2, true), member("db", 3, false)], far, across, shut: false };
        let line = served.arguments().unwrap().join(" ");
        for part in [
            "--dhcp-range=10.10.0.0,static,255.255.255.0,1h",
            "--dhcp-host=02:00:00:00:00:01,10.10.0.2,web",
            "--dhcp-host=02:00:00:00:00:01,set:side,10.10.0.3,db",
            "--host-record=db.inside.internal,10.10.0.3",
            "--host-record=far.inside.internal,10.10.0.4",
            "--local=/back.internal/",
            "--host-record=x.back.internal,10.10.1.9",
        ] {
            assert!(line.contains(part), "{part} in {line}");
        }
        assert!(!line.contains("--no-resolv"));
        let shut = Served { shut: true, ..served.clone() }.arguments().unwrap();
        assert!(shut.contains(&"--no-resolv".to_owned()));
        assert!(Served { members: vec![member("a,b", 2, true)], ..served }.arguments().is_err());
    }

    #[test]
    fn the_addresses_of_the_host_are_read() {
        let answer =
            r#"[{"ifname":"lo","addr_info":[{"local":"127.0.0.1","prefixlen":8}]},{"ifname":"x","addr_info":[]}]"#;
        assert_eq!(addresses(answer).unwrap(), [("lo".to_owned(), Ipv4Addr::LOCALHOST, 8)]);
        assert!(addresses("no").is_err());
        assert_eq!(answered(r#"[{"dst":"10.10.0.2","dev":"x"}]"#).unwrap(), BTreeSet::from([[10, 10, 0, 2].into()]));
        assert!(answered("").unwrap().is_empty());
    }
}
