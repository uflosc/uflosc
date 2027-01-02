// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a host is whose address changes (`uflosc_core::Changing`). The address is measured and kept beside the journal, like
//! those that devices report; everything that leads to the host follows it.

use std::{collections::BTreeMap, net::IpAddr};

use uflosc_core::{Host, on_the_internet, on_the_internet_v6, within};
use uflosc_protocol::{Here, LinkOrders};
use uflosc_store::{Addresses, now_ms};

use crate::{
    Workspace,
    dynamic::{CHANGE_EVERY_MS, CHANGES_AT_ONCE, Pace},
};

/// How old what another host heard from it may be: WireGuard makes a new key every two minutes while it talks.
const HEARD_MS: u64 = 180_000;

/// What is remembered until the next start.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    changes: BTreeMap<String, Pace>,
}

/// Who said where a host is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundBy {
    /// Its own network card.
    Card,
    /// Another host, which hears it from there.
    Host,
    /// A service elsewhere.
    Service,
}

/// Where a host was found, just now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// Its address of IPv4.
    pub ipv4: Option<std::net::Ipv4Addr>,
    /// Its address of IPv6.
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// Who said so.
    pub by: Option<FoundBy>,
    /// Why others do not reach it there, or nobody knows where it is, in English.
    pub problem: Option<String>,
}

/// Addresses that a provider gives to many customers at once: nobody gets in from outside.
fn shared(address: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    a == 100 && b & 0xc0 == 64
}

/// The address and the port of an endpoint that has an address, not a name.
fn literal(endpoint: &str) -> Option<(IpAddr, &str)> {
    let (at, port) = endpoint.rsplit_once(':')?;
    let inner = at.strip_prefix('[').and_then(|at| at.strip_suffix(']'));
    Some((inner.unwrap_or(at).parse().ok()?, port))
}

impl Workspace {
    /// The addresses a host is reached at now: those of the plan, or where it was found if they change.
    pub fn located(&self, host: &Host) -> Addresses {
        let six = host.addresses().find_map(|address| match address {
            IpAddr::V6(address) => Some(address),
            IpAddr::V4(_) => None,
        });
        let planned = Addresses { ipv4: host.public(), ipv6: six, changed_ms: 0 };
        let known = host.changing.as_ref().and_then(|_| self.journal.addresses(&host.id));
        let Some(known) = known else { return planned };
        // IPv6 only where the plan has it: a router lets nobody in there unless somebody told it to.
        let six = six.and(known.ipv6).or(six);
        Addresses { ipv4: known.ipv4.or(planned.ipv4), ipv6: six, changed_ms: known.changed_ms }
    }

    /// Where the other hosts reach it now. A name stays a name.
    pub(crate) fn endpoint(&self, host: &Host) -> Option<String> {
        let planned = host.link.as_ref()?.endpoint.clone()?;
        let place = self.located(host);
        let now = match literal(&planned) {
            Some((IpAddr::V4(_), port)) => place.ipv4.map(|address| format!("{address}:{port}")),
            Some((IpAddr::V6(_), port)) => place.ipv6.map(|address| format!("[{address}]:{port}")),
            None => None,
        };
        Some(now.unwrap_or(planned))
    }

    /// Since when a host is where it is; none: it was not found yet, or stays where the plan says.
    pub fn moved_ms(&self, host: &Host) -> Option<u64> {
        host.changing.as_ref()?;
        Some(self.journal.addresses(&host.id)?.changed_ms)
    }

    /// Where a host is, by what it and the others said last.
    pub fn found(&self, host: &Host) -> Found {
        let Some(said) = self.hosts.get(&host.id) else { return Found::default() };
        let Some(Here { card, asked, problem }) = &said.here else {
            let problem = Some("its agent does not say where it is: update uflosc there".to_owned());
            return Found { problem, ..Found::default() };
        };
        let (four, six) = split(card);
        let ipv6 = six.filter(|address| on_the_internet_v6(*address));
        if let Some(ipv4) = four.filter(|address| on_the_internet(*address)) {
            return Found { ipv4: Some(ipv4), ipv6, by: Some(FoundBy::Card), problem: None };
        }
        if let Some(four) = four.filter(|address| shared(*address)) {
            let problem = format!(
                "its provider shares the address {four} among customers: nobody gets in from outside with IPv4"
            );
            return Found { ipv4: None, ipv6, by: None, problem: Some(problem) };
        }
        let key = host.link.as_ref().and_then(|link| link.key.as_deref());
        // The newest word counts: whoever did not hear from it since still has the address from before. That holds against what
        // is known already too, whoever said that: what was heard before it changed would lead everybody back there.
        let known = self.journal.addresses(&host.id);
        let news = |seen: &&uflosc_protocol::Seen| {
            known.is_none_or(|known| {
                let same = match seen.address {
                    IpAddr::V4(address) => known.ipv4 == Some(address),
                    IpAddr::V6(address) => known.ipv6 == Some(address),
                };
                same || seen.since_ms.max(seen.heard_ms) > known.changed_ms
            })
        };
        let now = now_ms();
        let others = self.hosts.iter().filter(|(id, other)| **id != host.id && other.online(now));
        let heard = others.flat_map(|(_, other)| {
            let fresh = move |seen: &&uflosc_protocol::Seen| {
                Some(seen.key.as_str()) == key && other.reported_ms.saturating_sub(seen.heard_ms) < HEARD_MS
            };
            other.seen.iter().filter(fresh)
        });
        let heard = heard.filter(|seen| on_the_internet_at(seen.address)).filter(news).max_by_key(|seen| seen.since_ms);
        let (four, six) = split(heard.map(|seen| &seen.address));
        let mut found = Found { ipv4: four, ipv6: ipv6.or(six), by: heard.map(|_| FoundBy::Host), problem: None };
        if found.ipv4.is_none() {
            found.ipv4 = split(asked).0.filter(|address| on_the_internet(*address));
            if found.ipv4.is_some() {
                found.by = Some(FoundBy::Service);
            }
        }
        if found.ipv4.is_none() && host.public().is_some() {
            let nobody =
                || "nobody can say where it is: it is behind a router, and no other host hears it from outside";
            found.problem = problem.clone().or_else(|| Some(nobody().to_owned()));
        } else if let Some(at) = self.shut(host, found.ipv4) {
            found.problem = Some(format!(
                "nobody gets in from outside at {at}: the router in front does not pass it on, or its provider shares \
                 the address among customers"
            ));
        }
        found
    }

    /// Where another host tried to reach this one and did not.
    fn shut(&self, host: &Host, ipv4: Option<std::net::Ipv4Addr>) -> Option<std::net::SocketAddr> {
        let mine = self.knocks(host, ipv4);
        let tried = self.hosts.iter().filter(|(id, _)| **id != host.id).flat_map(|(_, other)| &other.tried);
        let there: Vec<_> = tried.filter(|one| mine.contains(&one.at)).collect();
        let open = |at| there.iter().any(|one| one.at == at && one.open);
        there.iter().find(|one| !open(one.at)).map(|one| one.at)
    }

    /// What should answer from outside at a host behind a router.
    fn knocks(&self, host: &Host, ipv4: Option<std::net::Ipv4Addr>) -> Vec<std::net::SocketAddr> {
        let Some(at) = ipv4 else { return Vec::new() };
        let web = self.cloud.web_names().any(|(_, there)| *there == host.id);
        let ports = [(!host.zones.is_empty()).then_some(53), web.then_some(443)];
        ports.into_iter().flatten().map(|port| (at, port).into()).collect()
    }

    /// Takes up where the hosts are now whose address changes.
    pub(crate) fn follow(&mut self, now_ms: u64) {
        let changing = self.cloud.hosts.values().filter(|host| host.changing.is_some());
        let found: Vec<_> = changing.map(|host| (host.id.clone(), self.found(host))).collect();
        for (id, found) in found {
            let before = self.journal.addresses(&id).copied();
            let known = before.unwrap_or_default();
            // What nobody can say stays as it was.
            let (ipv4, ipv6) = (found.ipv4.or(known.ipv4), found.ipv6.or(known.ipv6));
            if (ipv4.is_none() && ipv6.is_none()) || (ipv4, ipv6) == (known.ipv4, known.ipv6) {
                continue;
            }
            let pace = self.followed.changes.entry(id.clone()).or_default();
            if pace.allows(now_ms, CHANGE_EVERY_MS, CHANGES_AT_ONCE) {
                // What cannot be written now is tried again with the next report.
                let _ = self.journal.set_addresses(&id, Addresses { ipv4, ipv6, changed_ms: now_ms });
            }
        }
        let there = |id: &String| self.cloud.hosts.get(id).is_some_and(|host| host.changing.is_some());
        self.followed.changes.retain(|id, _| there(id));
    }

    /// What a host is to find out for that: where it is itself, from where others talk to it, and whether they are reached.
    pub(crate) fn lookout(&self, id: &str, orders: &mut LinkOrders) {
        let Some(this) = self.cloud.hosts.get(id) else { return };
        orders.changing = this.changing.as_ref().map(|one| uflosc_protocol::Changing { asks: one.asks.clone() });
        let others = self.cloud.hosts.values().filter(|host| host.id != id && host.changing.is_some());
        for other in others {
            let Some(key) = other.link.as_ref().and_then(|link| link.key.clone()) else { continue };
            if !orders.peers.iter().any(|peer| peer.key == key) {
                continue;
            }
            // Only whoever hears it from outside can say whether others get in there.
            let seen = self.hosts.get(id).into_iter().flat_map(|said| &said.seen).find(|seen| seen.key == key);
            if let (Some(IpAddr::V4(at)), Some(now)) = (seen.map(|seen| seen.address), self.located(other).ipv4)
                && at == now
            {
                orders.tries.extend(self.knocks(other, Some(now)));
            }
            orders.watched.push(key);
        }
    }

    /// The names in a zone that lead to a host whose address changes: others must not remember them for long.
    pub(crate) fn moving(&self, zone: &str) -> Vec<String> {
        let there = |id: &String| self.cloud.hosts.get(id).is_some_and(|host| host.changing.is_some());
        let ways = self.cloud.web_names().filter(|(name, host)| within(name, zone) && there(host));
        let servers = self.cloud.servers_of(zone).filter(|(_, host)| host.changing.is_some()).map(|(name, _)| name);
        ways.map(|(name, _)| name.clone()).chain(servers).collect()
    }
}

fn on_the_internet_at(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => on_the_internet(address),
        IpAddr::V6(address) => on_the_internet_v6(address),
    }
}

/// One of each kind.
fn split<'a>(all: impl IntoIterator<Item = &'a IpAddr>) -> (Option<std::net::Ipv4Addr>, Option<std::net::Ipv6Addr>) {
    let mut found = (None, None);
    for address in all {
        match address {
            IpAddr::V4(address) => found.0 = found.0.or(Some(*address)),
            IpAddr::V6(address) => found.1 = found.1.or(Some(*address)),
        }
    }
    found
}
