// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where this host is, and from where others whose address changes talk to it. Nobody on the internet is asked, unless the
//! plan names a service for that.
//!
//! What WireGuard knows only root sees: a unit of its own looks there ([`watch`]) and writes it down for the agent. The same
//! unit looks up the name of a host again that does not answer any more: WireGuard does that only once.

use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    path::Path,
    time::{Duration, Instant},
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use uflosc_agent::{now_ms, wireguard::feed};
use uflosc_protocol::{Here, LinkOrders, Seen, Tried};

use crate::{
    book::shorten,
    hypervisor::write,
    link::{CARD, Link},
    network::exists,
};

/// What [`watch`] sees, for the agent.
pub const STATE: &str = "/run/uflosc-watch/seen.json";

const EVERY: Duration = Duration::from_secs(5);
/// How long somebody who is at a name may be silent: this host says something every ten seconds, and gets an answer.
const SILENCE: Duration = Duration::from_secs(30);
/// How often a service elsewhere is asked at most.
const ASK_EVERY: Duration = Duration::from_secs(300);
/// How often to try whether others are reached.
const TRY_EVERY: Duration = Duration::from_secs(60);
const PATIENCE: Duration = Duration::from_secs(4);
/// The longest answer with an address in it.
const ANSWER_MAX: usize = 256;

/// The addresses this host talks to the internet with. Nothing is sent: the system only says which one it would take.
pub(crate) fn cards() -> Vec<IpAddr> {
    // Addresses for examples: nobody has them, and the way to them is the way to everybody.
    let to: [(&str, &str); 2] = [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9")];
    let from = |(here, there): (&str, &str)| {
        let socket = UdpSocket::bind(here).ok()?;
        socket.connect(there).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    to.into_iter().filter_map(from).filter(|address| !address.is_unspecified() && !address.is_loopback()).collect()
}

/// Asks a service where the question came from.
async fn asked(url: &str) -> Result<IpAddr> {
    let client = kernoid_http::Client::builder().timeout(Duration::from_secs(10)).build()?;
    let mut response = client.get(url).send().await.context("the service for the address cannot be reached")?;
    if !response.status().is_success() {
        bail!("the service for the address answers {}", response.status().as_u16());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > ANSWER_MAX {
            break;
        }
    }
    let address = std::str::from_utf8(&body).ok().and_then(|text| text.trim().parse().ok());
    address.context("the service for the address answers something else than an address")
}

/// What the agent found out, and when.
#[derive(Debug, Default)]
pub(crate) struct Whereabouts {
    card: Vec<IpAddr>,
    asked: Option<(Instant, String, Result<IpAddr, String>)>,
    tried: Option<(Instant, Vec<Tried>)>,
}

impl Whereabouts {
    /// Where this host is, if it was asked to say so.
    pub async fn here(&mut self, orders: &LinkOrders) -> Option<Here> {
        let changing = orders.changing.as_ref()?;
        let card = cards();
        if card != self.card {
            self.asked = None;
            self.card = card.clone();
        }
        if let Some(url) = &changing.asks {
            let fresh = self.asked.as_ref().is_some_and(|(at, before, _)| before == url && at.elapsed() < ASK_EVERY);
            if !fresh {
                let said = asked(url).await.map_err(|error| shorten(&format!("{error:#}")));
                self.asked = Some((Instant::now(), url.clone(), said));
            }
        } else {
            self.asked = None;
        }
        let said = self.asked.as_ref().map(|(.., said)| said);
        let problem = said.and_then(|said| said.as_ref().err().cloned());
        Some(Here { card, asked: said.and_then(|said| said.as_ref().ok().copied()), problem })
    }

    /// Whether others are reached where they should be.
    pub async fn tried(&mut self, orders: &LinkOrders) -> Vec<Tried> {
        let same = |tried: &[Tried]| tried.iter().map(|one| one.at).eq(orders.tries.iter().copied());
        let fresh = self.tried.as_ref().is_some_and(|(at, tried)| at.elapsed() < TRY_EVERY && same(tried));
        if !fresh {
            let mut all = tokio::task::JoinSet::new();
            for (number, at) in orders.tries.iter().copied().enumerate() {
                all.spawn_blocking(move || {
                    (number, Tried { at, open: TcpStream::connect_timeout(&at, PATIENCE).is_ok() })
                });
            }
            let mut tried = all.join_all().await;
            tried.sort_by_key(|(number, _)| *number);
            self.tried = Some((Instant::now(), tried.into_iter().map(|(_, tried)| tried).collect()));
        }
        self.tried.as_ref().map(|(_, tried)| tried.clone()).unwrap_or_default()
    }
}

/// From where others talk to this host, as [`watch`] wrote it down.
pub(crate) fn seen(orders: &LinkOrders, state: &Path) -> Vec<Seen> {
    let read = std::fs::read(state).ok().and_then(|file| serde_json::from_slice::<Vec<Seen>>(&file).ok());
    let mut seen = read.unwrap_or_default();
    seen.retain(|one| orders.watched.contains(&one.key));
    seen
}

/// A list of `wg show`: a key and what belongs to it in every line.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| line.split_once('\t'))
}

/// What is known of the others from before.
#[derive(Debug, Default)]
struct Watched {
    /// From where somebody talks, and since when.
    seen: BTreeMap<String, (IpAddr, u64)>,
    /// How much came from somebody, and when that changed last.
    came: BTreeMap<String, (u64, Instant)>,
}

impl Watched {
    /// Takes up the answers of `wg show … endpoints` and `… latest-handshakes`.
    fn look(&mut self, wanted: &[String], endpoints: &str, heard: &str, now_ms: u64) -> Vec<Seen> {
        self.seen.retain(|key, _| wanted.contains(key));
        let heard: BTreeMap<&str, u64> =
            pairs(heard).filter_map(|(key, at)| Some((key, at.parse::<u64>().ok()? * 1000))).collect();
        let mut all = Vec::new();
        for (key, at) in pairs(endpoints).filter(|(key, _)| wanted.iter().any(|one| one == key)) {
            let heard_ms = heard.get(key).copied().unwrap_or_default();
            let Ok(at) = at.parse::<SocketAddr>() else { continue };
            // Before anything came from there it is only where the plan says it is.
            if heard_ms == 0 {
                continue;
            }
            let address = at.ip().to_canonical();
            let known = self.seen.entry(key.to_owned()).or_insert((address, now_ms));
            if known.0 != address {
                *known = (address, now_ms);
            }
            all.push(Seen { key: key.to_owned(), address, since_ms: known.1, heard_ms });
        }
        all
    }

    /// Whether nothing came from somebody for a while, by the answer of `wg show … transfer`. Then the next answer takes as
    /// long again.
    fn silent(&mut self, key: &str, transfer: &str, now: Instant) -> bool {
        let came = pairs(transfer).find(|(one, _)| *one == key).and_then(|(_, both)| both.split('\t').next());
        let came = came.and_then(|came| came.parse().ok()).unwrap_or_default();
        let known = self.came.entry(key.to_owned()).or_insert((came, now));
        if known.0 != came {
            *known = (came, now);
        }
        let silent = now.saturating_duration_since(known.1) >= SILENCE;
        if silent {
            known.1 = now;
        }
        silent
    }
}

/// The others that are at a name, not at an address.
fn named(orders: &LinkOrders) -> impl Iterator<Item = (&str, &str)> {
    let at = orders.peers.iter().filter_map(|peer| Some((peer.key.as_str(), peer.endpoint.as_deref()?)));
    at.filter(|(_, endpoint)| endpoint.parse::<SocketAddr>().is_err())
}

/// Looks at the link until interrupted, and writes what it sees to `state`.
pub fn watch(link: &Link, state: &Path) -> Result<()> {
    let show = |what: &str| feed("wg", &["show", CARD, what], "");
    let (mut watched, mut written, mut said) = (Watched::default(), None, String::new());
    loop {
        let mut round = || -> Result<()> {
            let Some(orders) = link.orders()?.filter(|_| exists(CARD)) else { return Ok(()) };
            // Asked first: whoever was heard until then is at the place that is asked for after that, or at a newer one.
            let heard = if orders.watched.is_empty() { String::new() } else { show("latest-handshakes")? };
            let endpoints = match orders.watched.is_empty() && named(&orders).next().is_none() {
                true => String::new(),
                false => show("endpoints")?,
            };
            let seen = match orders.watched.is_empty() {
                true => Vec::new(),
                false => watched.look(&orders.watched, &endpoints, &heard, now_ms()),
            };
            if written.as_ref() != Some(&seen) {
                write(state, &seen)?;
                written = Some(seen);
            }
            let transfer = if named(&orders).next().is_some() { show("transfer")? } else { String::new() };
            for (key, name) in named(&orders) {
                if !watched.silent(key, &transfer, Instant::now()) {
                    continue;
                }
                let at = pairs(&endpoints).find(|(one, _)| *one == key).and_then(|(_, at)| at.parse().ok());
                // The system's resolver remembers it for as long as it may. Nobody there: it is asked again.
                let mut found = name.to_socket_addrs().with_context(|| format!("{name} is not found"))?;
                let found = found.next().with_context(|| format!("{name} has no address"))?;
                if at != Some(found) {
                    feed("wg", &["set", CARD, "peer", key, "endpoint", &found.to_string()], "")?;
                    eprintln!("{name} is at {found} now");
                }
            }
            Ok(())
        };
        match round() {
            Ok(()) => said.clear(),
            Err(error) => {
                let text = format!("{error:#}");
                if text != said {
                    eprintln!("{text}");
                    said = text;
                }
            }
        }
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    #[test]
    fn others_are_seen_where_they_talk_from() {
        let mut watched = Watched::default();
        let wanted = [KEY.to_owned()];
        let at = |address: &str| format!("{KEY}\t{address}:51820\nother\t198.51.100.1:1\n");
        let heard = format!("{KEY}\t1700000000\nother\t1700000000\n");
        // Nothing came from it yet: that is only where it was looked for.
        assert_eq!(watched.look(&wanted, &at("203.0.113.7"), &format!("{KEY}\t0\n"), 1), []);
        let one = |address: &str, since_ms| Seen {
            key: KEY.into(),
            address: address.parse().unwrap(),
            since_ms,
            heard_ms: 1_700_000_000_000,
        };
        assert_eq!(watched.look(&wanted, &at("203.0.113.7"), &heard, 2), [one("203.0.113.7", 2)]);
        assert_eq!(watched.look(&wanted, &at("203.0.113.7"), &heard, 3), [one("203.0.113.7", 2)]);
        assert_eq!(watched.look(&wanted, &at("203.0.113.8"), &heard, 4), [one("203.0.113.8", 4)]);
        assert_eq!(watched.look(&wanted, &format!("{KEY}\t(none)\n"), &heard, 5), []);
        assert_eq!(watched.look(&[], &at("203.0.113.8"), &heard, 6), []);
    }

    #[test]
    fn a_name_is_looked_up_again_after_a_silence() {
        let (mut watched, start) = (Watched::default(), Instant::now());
        let mut silent = |came: u64, after: u64| {
            watched.silent(KEY, &format!("{KEY}\t{came}\t99\n"), start + Duration::from_secs(after))
        };
        assert!(!silent(5, 0) && !silent(6, 20) && !silent(6, 45));
        assert!(silent(6, 50) && !silent(6, 55) && silent(6, 80) && !silent(7, 120));
    }
}
